use std::fs::{self, File};
use std::io::{self, ErrorKind, Write};
use std::path::{Component, Path, PathBuf};
use std::str::FromStr;

use fastembed::{Bgem3Embedding, Bgem3Model, EmbeddingModel, TextEmbedding};

use crate::RetrievalError;

const TOKENIZER_FILES: [&str; 4] = [
    "tokenizer.json",
    "config.json",
    "special_tokens_map.json",
    "tokenizer_config.json",
];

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
    let directory = model.directory(cache_dir);
    fs::create_dir_all(&directory)?;

    let client = reqwest::blocking::Client::builder()
        .user_agent(concat!("rust-rag/", env!("CARGO_PKG_VERSION")))
        .build()?;
    let info = model.assets()?;

    for asset in model.required_files()? {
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
        let mut response = client.get(url).send()?.error_for_status()?;
        let temporary_path = destination.with_extension("download-part");
        let mut file = File::create(&temporary_path)?;
        if let Err(error) = io::copy(&mut response, &mut file) {
            let _ = fs::remove_file(&temporary_path);
            return Err(RetrievalError::Io(error));
        }
        file.flush()?;
        file.sync_all()?;
        if fs::metadata(&temporary_path)?.len() == 0 {
            fs::remove_file(&temporary_path)?;
            return Err(RetrievalError::InvalidInput(
                "model server returned an empty asset",
            ));
        }
        match fs::remove_file(&destination) {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(RetrievalError::Io(error)),
        }
        fs::rename(temporary_path, destination)?;
    }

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
