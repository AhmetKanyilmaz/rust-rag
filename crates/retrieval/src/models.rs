use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{ErrorKind, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::str::FromStr;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering as AtomicOrdering;

use fastembed::{Bgem3Embedding, Bgem3Model, EmbeddingModel, TextEmbedding};
use sha2::{Digest, Sha256};

use crate::RetrievalError;

const TOKENIZER_FILES: [&str; 4] = [
    "tokenizer.json",
    "config.json",
    "special_tokens_map.json",
    "tokenizer_config.json",
];
const INTEGRITY_MANIFEST: &str = ".integrity-sha256";

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ModelDownloadProgress {
    pub asset: String,
    pub completed_bytes: u64,
    pub total_bytes: Option<u64>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum LocalEmbeddingModel {
    #[default]
    MultilingualE5Small,
    BgeM3,
}

impl LocalEmbeddingModel {
    pub fn id(self) -> &'static str {
        match self {
            Self::MultilingualE5Small => "multilingual-e5-small",
            Self::BgeM3 => "bge-m3",
        }
    }

    pub fn storage_id(self) -> String {
        format!("{}@{}", self.id(), self.revision())
    }

    fn revision(self) -> &'static str {
        match self {
            Self::MultilingualE5Small => "614241f622f53c4eeff9890bdc4f31cfecc418b3",
            Self::BgeM3 => "2b34e84df040034d4b9eabb62383a87c18955822",
        }
    }

    fn assets(self) -> Result<ModelAssets, RetrievalError> {
        let model = match self {
            Self::MultilingualE5Small => {
                let info = TextEmbedding::get_model_info(&EmbeddingModel::MultilingualE5Small)
                    .map_err(|error| RetrievalError::FastEmbed(error.to_string()))?;
                ModelAssets {
                    repository: info.model_code.clone(),
                    model_file: info.model_file.clone(),
                    remote_model_file: info.model_file.clone(),
                    additional_files: info.additional_files.clone(),
                    dimensions: info.dim,
                }
            }
            Self::BgeM3 => {
                let info = Bgem3Embedding::get_model_info(&Bgem3Model::BGEM3Q);
                ModelAssets {
                    repository: info.model_code,
                    model_file: "model.onnx".to_owned(),
                    remote_model_file: info.model_file,
                    additional_files: info.additional_files,
                    dimensions: info.dim,
                }
            }
        };
        Ok(model)
    }

    fn directory(self, cache_dir: &Path) -> PathBuf {
        cache_dir.join(self.id())
    }

    fn required_files(self) -> Result<Vec<String>, RetrievalError> {
        let info = self.assets()?;
        let mut files = vec![info.model_file];
        files.extend(info.additional_files);
        files.extend(TOKENIZER_FILES.iter().map(|file| (*file).to_owned()));
        files.sort();
        files.dedup();
        Ok(files)
    }

    pub(crate) fn dimensions(self) -> Result<usize, RetrievalError> {
        Ok(self.assets()?.dimensions)
    }
}

struct ModelAssets {
    repository: String,
    model_file: String,
    remote_model_file: String,
    additional_files: Vec<String>,
    dimensions: usize,
}

impl FromStr for LocalEmbeddingModel {
    type Err = RetrievalError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "multilingual-e5-small" => Ok(Self::MultilingualE5Small),
            "bge-m3" => Ok(Self::BgeM3),
            other => Err(RetrievalError::UnsupportedModel(other.to_owned())),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EmbeddingModelDescriptor {
    pub id: &'static str,
    pub dimensions: usize,
    pub description: &'static str,
    pub recommended: bool,
}

pub fn embedding_models() -> Result<[EmbeddingModelDescriptor; 2], RetrievalError> {
    Ok([
        EmbeddingModelDescriptor {
            id: LocalEmbeddingModel::MultilingualE5Small.id(),
            dimensions: LocalEmbeddingModel::MultilingualE5Small
                .assets()?
                .dimensions,
            description: "Lightweight multilingual retrieval model (recommended default)",
            recommended: true,
        },
        EmbeddingModelDescriptor {
            id: LocalEmbeddingModel::BgeM3.id(),
            dimensions: LocalEmbeddingModel::BgeM3.assets()?.dimensions,
            description: "Quantized multilingual dense model; higher resource requirements",
            recommended: false,
        },
    ])
}

pub fn model_is_downloaded(
    model: LocalEmbeddingModel,
    cache_dir: &Path,
) -> Result<bool, RetrievalError> {
    let directory = model.directory(cache_dir);
    for asset in model.required_files()? {
        if !nonempty_file(&directory.join(asset))? {
            return Ok(false);
        }
    }
    Ok(true)
}

pub fn download_model(model: LocalEmbeddingModel, cache_dir: &Path) -> Result<(), RetrievalError> {
    download_model_with_progress(model, cache_dir, &AtomicBool::new(false), |_| {})
}

pub fn download_model_with_progress(
    model: LocalEmbeddingModel,
    cache_dir: &Path,
    cancelled: &AtomicBool,
    mut progress: impl FnMut(ModelDownloadProgress),
) -> Result<(), RetrievalError> {
    let directory = model.directory(cache_dir);
    fs::create_dir_all(&directory)?;

    let client = reqwest::blocking::Client::builder()
        .user_agent(concat!("rust-rag/", env!("CARGO_PKG_VERSION")))
        .build()?;
    let info = model.assets()?;
    let required_files = model.required_files()?;
    let manifest = directory.join(INTEGRITY_MANIFEST);
    if verify_model_integrity(model, cache_dir)? {
        return Ok(());
    }

    let mut checksums = Vec::with_capacity(required_files.len());

    for asset in required_files {
        if cancelled.load(AtomicOrdering::Relaxed) {
            return Err(RetrievalError::Cancelled);
        }
        let relative_path = Path::new(&asset);
        if relative_path
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
        {
            return Err(RetrievalError::InvalidInput(
                "embedding model contains an invalid asset path",
            ));
        }
        let destination = directory.join(relative_path);
        if nonempty_file(&destination)? {
            continue;
        }
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent)?;
        }

        let remote_asset = if asset == info.model_file {
            &info.remote_model_file
        } else {
            &asset
        };
        let url = format!(
            "https://huggingface.co/{}/resolve/{}/{remote_asset}",
            info.repository,
            model.revision()
        );
        let temporary_path = destination.with_extension("download-part");
        download_asset(
            &client,
            &url,
            &temporary_path,
            cancelled,
            &asset,
            &mut progress,
        )?;
        if fs::metadata(&temporary_path)?.len() == 0 {
            return Err(RetrievalError::InvalidInput(
                "model server returned an empty asset",
            ));
        }
        replace_file(&temporary_path, &destination)?;
        checksums.push((asset, sha256_file(&destination)?));
    }

    write_integrity_manifest(&manifest, model, &checksums)?;
    Ok(())
}

pub fn verify_model_integrity(
    model: LocalEmbeddingModel,
    cache_dir: &Path,
) -> Result<bool, RetrievalError> {
    let directory = model.directory(cache_dir);
    let manifest = match fs::read_to_string(directory.join(INTEGRITY_MANIFEST)) {
        Ok(contents) => contents,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(RetrievalError::Io(error)),
    };
    let mut lines = manifest.lines();
    if lines.next() != Some(model.storage_id().as_str()) {
        return Ok(false);
    }
    let mut recorded = HashMap::new();
    for line in lines {
        let Some((filename, digest)) = line.split_once(' ') else {
            return Ok(false);
        };
        if digest.len() != 64 || !digest.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Ok(false);
        }
        recorded.insert(filename, digest.to_ascii_lowercase());
    }
    let required_files = model.required_files()?;
    if recorded.len() != required_files.len() {
        return Ok(false);
    }
    for filename in required_files {
        let Some(expected) = recorded.get(filename.as_str()) else {
            return Ok(false);
        };
        let path = directory.join(&filename);
        if !nonempty_file(&path)? || sha256_file(&path)? != *expected {
            return Ok(false);
        }
    }
    Ok(true)
}

pub fn model_has_integrity_manifest(
    model: LocalEmbeddingModel,
    cache_dir: &Path,
) -> Result<bool, RetrievalError> {
    let path = model.directory(cache_dir).join(INTEGRITY_MANIFEST);
    match fs::metadata(path) {
        Ok(metadata) => Ok(metadata.is_file()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(RetrievalError::Io(error)),
    }
}

pub fn delete_model_cache(
    model: LocalEmbeddingModel,
    cache_dir: &Path,
) -> Result<(), RetrievalError> {
    let directory = model.directory(cache_dir);
    match fs::remove_dir_all(directory) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(RetrievalError::Io(error)),
    }
}

fn download_asset(
    client: &reqwest::blocking::Client,
    url: &str,
    temporary_path: &Path,
    cancelled: &AtomicBool,
    asset: &str,
    progress: &mut impl FnMut(ModelDownloadProgress),
) -> Result<(), RetrievalError> {
    let existing = match fs::metadata(temporary_path) {
        Ok(metadata) => metadata.len(),
        Err(error) if error.kind() == ErrorKind::NotFound => 0,
        Err(error) => return Err(RetrievalError::Io(error)),
    };
    let mut request = client.get(url);
    if existing > 0 {
        request = request.header(reqwest::header::RANGE, format!("bytes={existing}-"));
    }
    let mut response = request.send()?;
    if response.status() == reqwest::StatusCode::RANGE_NOT_SATISFIABLE && existing > 0 {
        fs::remove_file(temporary_path)?;
        return download_asset(client, url, temporary_path, cancelled, asset, progress);
    }
    response.error_for_status_ref()?;

    let append = existing > 0 && response.status() == reqwest::StatusCode::PARTIAL_CONTENT;
    if append {
        let range = response
            .headers()
            .get(reqwest::header::CONTENT_RANGE)
            .and_then(|value| value.to_str().ok())
            .ok_or(RetrievalError::InvalidInput(
                "model server returned an invalid resume response",
            ))?;
        if !range.starts_with(&format!("bytes {existing}-")) {
            return Err(RetrievalError::InvalidInput(
                "model server returned an unexpected resumed byte range",
            ));
        }
    }
    let total_bytes = response
        .headers()
        .get(reqwest::header::CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok())
        .map(|length| {
            if append {
                existing.saturating_add(length)
            } else {
                length
            }
        });
    let mut file = if append {
        fs::OpenOptions::new().append(true).open(temporary_path)?
    } else {
        File::create(temporary_path)?
    };
    let mut completed_bytes = if append { existing } else { 0 };
    progress(ModelDownloadProgress {
        asset: asset.to_owned(),
        completed_bytes,
        total_bytes,
    });
    let mut buffer = [0; 64 * 1024];
    loop {
        if cancelled.load(AtomicOrdering::Relaxed) {
            file.flush()?;
            file.sync_all()?;
            return Err(RetrievalError::Cancelled);
        }
        let read = match response.read(&mut buffer) {
            Ok(read) => read,
            Err(error) => return Err(RetrievalError::Io(error)),
        };
        if read == 0 {
            break;
        }
        file.write_all(&buffer[..read])?;
        completed_bytes = completed_bytes.saturating_add(read as u64);
        progress(ModelDownloadProgress {
            asset: asset.to_owned(),
            completed_bytes,
            total_bytes,
        });
    }
    file.flush()?;
    file.sync_all()?;
    Ok(())
}

fn sha256_file(path: &Path) -> Result<String, RetrievalError> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0; 64 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

fn write_integrity_manifest(
    path: &Path,
    model: LocalEmbeddingModel,
    checksums: &[(String, String)],
) -> Result<(), RetrievalError> {
    let temporary_path = path.with_extension("tmp");
    let mut contents = format!("{}\n", model.storage_id());
    for (filename, checksum) in checksums {
        contents.push_str(filename);
        contents.push(' ');
        contents.push_str(checksum);
        contents.push('\n');
    }
    let mut file = File::create(&temporary_path)?;
    file.write_all(contents.as_bytes())?;
    file.sync_all()?;
    replace_file(&temporary_path, path)?;
    Ok(())
}

fn replace_file(source: &Path, destination: &Path) -> Result<(), RetrievalError> {
    match fs::remove_file(destination) {
        Ok(()) => {}
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => return Err(RetrievalError::Io(error)),
    }
    fs::rename(source, destination)?;
    Ok(())
}

pub(crate) fn missing_model_files(
    model: LocalEmbeddingModel,
    cache_dir: &Path,
) -> Result<Vec<String>, RetrievalError> {
    let directory = model.directory(cache_dir);
    let mut missing = Vec::new();
    for asset in model.required_files()? {
        if !nonempty_file(&directory.join(&asset))? {
            missing.push(asset);
        }
    }
    Ok(missing)
}

pub(crate) fn model_directory(model: LocalEmbeddingModel, cache_dir: &Path) -> PathBuf {
    model.directory(cache_dir)
}

pub(crate) fn tokenizer_asset_names() -> [&'static str; 4] {
    TOKENIZER_FILES
}

fn nonempty_file(path: &Path) -> Result<bool, RetrievalError> {
    match fs::metadata(path) {
        Ok(metadata) => Ok(metadata.is_file() && metadata.len() > 0),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(RetrievalError::Io(error)),
    }
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;
    use std::thread;
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;

    #[test]
    fn resumed_asset_download_reports_deterministic_progress() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("local test server should bind");
        let address = listener
            .local_addr()
            .expect("local test server address should be available");
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("download request should connect");
            let mut request = Vec::new();
            loop {
                let mut chunk = [0; 512];
                let read = stream
                    .read(&mut chunk)
                    .expect("download request should be readable");
                if read == 0 {
                    break;
                }
                request.extend_from_slice(&chunk[..read]);
                if request.windows(4).any(|window| window == b"\r\n\r\n") {
                    break;
                }
            }
            let request = String::from_utf8_lossy(&request).to_ascii_lowercase();
            assert!(request.contains("range: bytes=3-"));
            stream
                .write_all(
                    b"HTTP/1.1 206 Partial Content\r\nContent-Length: 3\r\nContent-Range: bytes 3-5/6\r\nConnection: close\r\n\r\nlo!",
                )
                .expect("mock download response should be written");
        });
        let directory =
            std::env::temp_dir().join(format!("rust-rag-download-test-{}", std::process::id()));
        fs::create_dir_all(&directory).expect("temporary directory should be created");
        let part_path = directory.join("asset.download-part");
        fs::write(&part_path, b"hel").expect("partial model file should be created");
        let client = reqwest::blocking::Client::builder()
            .no_proxy()
            .build()
            .expect("test client should build");
        let cancellation = AtomicBool::new(false);
        let mut updates = Vec::new();

        download_asset(
            &client,
            &format!("http://{address}/asset"),
            &part_path,
            &cancellation,
            "model.onnx",
            &mut |update| updates.push(update),
        )
        .expect("asset download should resume");

        server.join().expect("mock server should finish");
        assert_eq!(
            fs::read(&part_path).expect("downloaded file should be readable"),
            b"hello!"
        );
        assert_eq!(updates.last().map(|update| update.completed_bytes), Some(6));
        assert_eq!(
            updates.last().and_then(|update| update.total_bytes),
            Some(6)
        );
        fs::remove_dir_all(directory).expect("temporary directory should be removed");
    }

    #[test]
    fn integrity_manifest_detects_changed_model_assets() {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock should be after Unix epoch")
            .as_nanos();
        let directory = std::env::temp_dir().join(format!(
            "rust-rag-integrity-test-{}-{timestamp}",
            std::process::id()
        ));
        let model = LocalEmbeddingModel::MultilingualE5Small;
        let model_dir = model.directory(&directory);
        fs::create_dir_all(&model_dir).expect("model directory should be created");
        let checksums: Vec<_> = model
            .required_files()
            .expect("required files should be available")
            .into_iter()
            .map(|filename| {
                let path = model_dir.join(&filename);
                fs::create_dir_all(path.parent().expect("asset path should have a parent"))
                    .expect("asset parent should be created");
                fs::write(&path, filename.as_bytes()).unwrap_or_else(|error| {
                    panic!("test asset {path:?} should be written: {error}")
                });
                (
                    filename,
                    sha256_file(&path).expect("asset checksum should be calculated"),
                )
            })
            .collect();
        write_integrity_manifest(&model_dir.join(INTEGRITY_MANIFEST), model, &checksums)
            .expect("integrity manifest should be written");

        assert!(verify_model_integrity(model, &directory).expect("verification should run"));
        let asset = model_dir.join(&checksums[0].0);
        fs::write(asset, b"changed").expect("corrupted test asset should be written");
        assert!(!verify_model_integrity(model, &directory).expect("verification should run"));

        fs::remove_dir_all(directory).expect("temporary directory should be removed");
    }
}
