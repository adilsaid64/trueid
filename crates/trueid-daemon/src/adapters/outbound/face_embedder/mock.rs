use trueid_core::ports::{FaceEmbedError, FaceEmbedder};
use trueid_core::{Embedding, Frame};

pub struct MockFaceEmbedder {
    embedding: Embedding,
    id: String,
}

impl MockFaceEmbedder {
    pub fn new(embedding: Embedding) -> Self {
        Self {
            id: format!("mock:const:dim{}", embedding.dim()),
            embedding,
        }
    }
}

impl FaceEmbedder for MockFaceEmbedder {
    fn embed(&self, _frame: &Frame) -> Result<Embedding, FaceEmbedError> {
        Ok(self.embedding.clone())
    }

    fn embedder_id(&self) -> &str {
        &self.id
    }

    fn embedding_dim(&self) -> usize {
        self.embedding.dim()
    }
}
