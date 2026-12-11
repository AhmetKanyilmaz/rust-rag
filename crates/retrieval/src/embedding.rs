use std::fs;
use std::path::Path;

use fastembed::{
    Bgem3Embedding, EmbeddingModel, InitOptionsUserDefined, Pooling, TextEmbedding, TokenizerFiles,
    UserDefinedEmbeddingModel,
};

use crate::RetrievalError;
use crate::models::{LocalEmbeddingModel, missing_model_files, model_directory};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InputKind {
    Query,
    Passage,
}

/// Produces vectors for queries and passages using model-appropriate input
/// formatting. Providers may reuse loaded models between calls.
pub trait EmbeddingProvider {
    fn model_id(&self) -> &str;
    fn dimensions(&self) -> usize;
    fn embed(&mut self, texts: &[&str], kind: InputKind) -> Result<Vec<Vec<f32>>, RetrievalError>;
}

enum Engine {
    E5(TextEmbedding),
    BgeM3(Bgem3Embedding),
}

/// FastEmbed-backed CPU provider. Model assets are read only from the supplied
/// cache directory; model downloads are performed by the explicit download API.
pub struct FastEmbedProvider {
    model: LocalEmbeddingModel,
    model_id: String,
    dimensions: usize,
    batch_size: usize,
    engine: Engine,
}

impl FastEmbedProvider {
    pub fn open(
        model: LocalEmbeddingModel,
        cache_dir: &Path,
        batch_size: usize,
    ) -> Result<Self, RetrievalError> {
        if batch_size == 0 {
            return Err(RetrievalError::InvalidInput(
                "embedding batch size must be greater than zero",
            ));
        }

        let missing = missing_model_files(model, cache_dir)?;
        if !missing.is_empty() {
            return Err(RetrievalError::MissingModelFiles {
                model: model.id().to_owned(),
                files: missing,
            });
        }
        let directory = model_directory(model, cache_dir);
        let engine = match model {
            LocalEmbeddingModel::MultilingualE5Small => Engine::E5(load_e5(&directory)?),
            LocalEmbeddingModel::BgeM3 => Engine::BgeM3(load_bge_m3(&directory)?),
        };
        let dimensions = model.dimensions()?;
        let model_id = model.storage_id();

        Ok(Self {
            model,
            model_id,
            dimensions,
            batch_size,
            engine,
        })
    }

    /// Re-tune the inference batch size without reloading the model weights.
    pub fn set_batch_size(&mut self, batch_size: usize) -> Result<(), RetrievalError> {
        if batch_size == 0 {
            return Err(RetrievalError::InvalidInput(
                "embedding batch size must be greater than zero",
            ));
        }
        self.batch_size = batch_size;
        Ok(())
    }

    pub fn batch_size(&self) -> usize {
        self.batch_size
    }
}

impl EmbeddingProvider for FastEmbedProvider {
    fn model_id(&self) -> &str {
        &self.model_id
    }

    fn dimensions(&self) -> usize {
        self.dimensions
    }

    fn embed(&mut self, texts: &[&str], kind: InputKind) -> Result<Vec<Vec<f32>>, RetrievalError> {
        let vectors = match (&mut self.engine, self.model) {
            (Engine::E5(engine), LocalEmbeddingModel::MultilingualE5Small) => {
                let formatted: Vec<String> =
                    texts.iter().map(|text| e5_input(text, kind)).collect();
                engine
                    .embed(&formatted, Some(self.batch_size))
                    .map_err(|error| RetrievalError::FastEmbed(error.to_string()))?
            }
            (Engine::BgeM3(engine), LocalEmbeddingModel::BgeM3) => {
                engine
                    .embed(texts, Some(self.batch_size))
                    .map_err(|error| RetrievalError::FastEmbed(error.to_string()))?
                    .dense
            }
            _ => {
                return Err(RetrievalError::InvalidInput(
                    "embedding model and loaded runtime do not match",
                ));
            }
        };
        if let Some(vector) = vectors
            .iter()
            .find(|vector| vector.len() != self.dimensions)
        {
            return Err(RetrievalError::InvalidEmbedding {
                expected: self.dimensions,
                actual: vector.len(),
            });
        }
        Ok(vectors)
    }
}

fn e5_input(text: &str, kind: InputKind) -> String {
    let prefix = match kind {
        InputKind::Query => "query: ",
        InputKind::Passage => "passage: ",
    };
    format!("{prefix}{text}")
}

fn load_e5(directory: &Path) -> Result<TextEmbedding, RetrievalError> {
    let info = TextEmbedding::get_model_info(&EmbeddingModel::MultilingualE5Small)
        .map_err(|error| RetrievalError::FastEmbed(error.to_string()))?;
    let tokenizer_files = read_tokenizer_files(directory)?;
    let mut model = UserDefinedEmbeddingModel::new(
        fs::read(directory.join(&info.model_file))?,
        tokenizer_files,
    )
    .with_pooling(Pooling::Mean);
    model.output_key = info.output_key.clone();
    TextEmbedding::try_new_from_user_defined(
        model,
        InitOptionsUserDefined::new().with_max_length(512),
    )
    .map_err(|error| RetrievalError::FastEmbed(error.to_string()))
}

fn load_bge_m3(directory: &Path) -> Result<Bgem3Embedding, RetrievalError> {
    Bgem3Embedding::try_new_from_path(
        directory,
        read_tokenizer_files(directory)?,
        InitOptionsUserDefined::new().with_max_length(512),
    )
    .map_err(|error| RetrievalError::FastEmbed(error.to_string()))
}

fn read_tokenizer_files(directory: &Path) -> Result<TokenizerFiles, RetrievalError> {
    let [tokenizer, config, special_tokens, tokenizer_config] =
        crate::models::tokenizer_asset_names();
    Ok(TokenizerFiles {
        tokenizer_file: fs::read(directory.join(tokenizer))?,
        config_file: fs::read(directory.join(config))?,
        special_tokens_map_file: fs::read(directory.join(special_tokens))?,
        tokenizer_config_file: fs::read(directory.join(tokenizer_config))?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn e5_uses_different_query_and_passage_prefixes() {
        assert_eq!(
            e5_input("Türkçe arama", InputKind::Query),
            "query: Türkçe arama"
        );
        assert_eq!(
            e5_input("Türkçe belge", InputKind::Passage),
            "passage: Türkçe belge"
        );
    }
}
