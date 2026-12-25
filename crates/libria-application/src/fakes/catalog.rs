use std::num::NonZeroUsize;
use std::sync::{Mutex, PoisonError};

use libria_domain::{
    AccessRefusal, ConversationMemory, FileHeader, ModelFile, ModelFormat, RemoteFile, RemoteModel,
    RemotePackage, RepositoryFacts, RepositoryId,
};

use crate::ports::{CatalogError, ModelCatalog, Page, PageCursor, PageRequest};

/// A catalogue that holds the models and files a test gives it, in that
/// order, and can be told to fail, so use cases can be tested without a
/// network. It keeps count of the headers it was asked to read, which a
/// real one would download. Its cursors are the position of the next page's first model.
#[derive(Debug, Default)]
pub struct FakeModelCatalog {
    models: Vec<RemoteModel>,
    files: Vec<(RepositoryId, Vec<ModelFile>)>,
    facts: Vec<(RepositoryId, RepositoryFacts)>,
    facts_failure: Option<CatalogError>,
    headers: Vec<(RemoteFile, Option<FileHeader>)>,
    // A `Mutex` lets a method that only borrows the catalogue note the
    // call, whatever thread it comes from.
    headers_read: Mutex<Vec<RemoteFile>>,
    access: Vec<(RepositoryId, Result<(), AccessRefusal>)>,
    conversations: Vec<(String, ConversationMemory)>,
    memories_read: Mutex<Vec<String>>,
    memory_failure: Option<CatalogError>,
    failure: Option<CatalogError>,
}

impl FakeModelCatalog {
    /// A catalogue holding `models`, listed in this order.
    pub fn with_models(models: Vec<RemoteModel>) -> Self {
        Self {
            models,
            ..Self::default()
        }
    }

    /// The same catalogue, where `repository` holds `files`.
    pub fn with_files(mut self, repository: RepositoryId, files: Vec<ModelFile>) -> Self {
        self.files.push((repository, files));
        self
    }

    /// The same catalogue, which says `facts` of `repository`. It says
    /// nothing (the default facts) of a repository whose files it holds, and
    /// what its search result says of a model.
    pub fn with_facts(mut self, repository: RepositoryId, facts: RepositoryFacts) -> Self {
        self.facts.push((repository, facts));
        self
    }

    /// The same catalogue, which lists files but fails with `error` when
    /// asked for the facts of a repository.
    pub fn without_facts(mut self, error: CatalogError) -> Self {
        self.facts_failure = Some(error);
        self
    }

    /// The same catalogue, which answers `access` when asked whether the user
    /// may download the files of `repository`. Without it, a gated repository
    /// is refused for want of a token, and any other is open.
    pub fn with_access(
        mut self,
        repository: RepositoryId,
        access: Result<(), AccessRefusal>,
    ) -> Self {
        self.access.push((repository, access));
        self
    }

    /// The same catalogue, where the header of `file` reads as `header`;
    /// `None` for one too long to read.
    pub fn with_header(mut self, file: &RemoteFile, header: Option<FileHeader>) -> Self {
        self.headers.push((file.clone(), header));
        self
    }

    /// The same catalogue, where a conversation takes `memory` in the models
    /// whose main file is `name`. In the others, it is not known.
    pub fn with_conversation_memory(mut self, name: &str, memory: ConversationMemory) -> Self {
        self.conversations.push((name.to_owned(), memory));
        self
    }

    /// The same catalogue, which fails with `error` when asked what a
    /// conversation takes in a model.
    pub fn without_conversation_memory(mut self, error: CatalogError) -> Self {
        self.memory_failure = Some(error);
        self
    }

    /// The main file of each model whose memory was asked for, oldest first.
    pub fn memories_read(&self) -> Vec<String> {
        self.memories_read
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The files whose header was asked for, oldest first.
    pub fn headers_read(&self) -> Vec<RemoteFile> {
        self.headers_read
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// A catalogue that fails every call with `error`, as when it cannot
    /// be reached.
    pub fn failing(error: CatalogError) -> Self {
        Self {
            failure: Some(error),
            ..Self::default()
        }
    }

    fn check_reachable(&self) -> Result<(), CatalogError> {
        match &self.failure {
            Some(error) => Err(error.clone()),
            None => Ok(()),
        }
    }
}

impl ModelCatalog for FakeModelCatalog {
    fn search(
        &self,
        text: &str,
        format: Option<ModelFormat>,
        page: &PageRequest,
    ) -> Result<Page<RemoteModel>, CatalogError> {
        self.check_reachable()?;
        let start = match &page.after {
            Some(cursor) => position_in(cursor)?,
            None => 0,
        };
        let text = text.to_lowercase();
        let matches: Vec<_> = self
            .models
            .iter()
            .filter(|model| model.repository.as_str().to_lowercase().contains(&text))
            .filter(|model| format.is_none_or(|format| model.offers(format)))
            .collect();
        let end = matches.len().min(start.saturating_add(page.size.get()));
        let items = matches.get(start..end).unwrap_or_default();
        Ok(Page {
            items: items.iter().map(|&model| model.clone()).collect(),
            next: (end < matches.len()).then(|| PageCursor::new(end.to_string())),
        })
    }

    fn list_files(&self, repository: &RepositoryId) -> Result<Vec<ModelFile>, CatalogError> {
        self.check_reachable()?;
        self.files
            .iter()
            .find(|(id, _)| id == repository)
            .map(|(_, files)| files.clone())
            .ok_or(CatalogError::RepositoryNotFound)
    }

    fn facts(&self, repository: &RepositoryId) -> Result<RepositoryFacts, CatalogError> {
        self.check_reachable()?;
        if let Some(error) = &self.facts_failure {
            return Err(error.clone());
        }
        let told = self.facts.iter().find(|(id, _)| id == repository);
        let found = self
            .models
            .iter()
            .find(|model| model.repository == *repository);
        let listed = self.files.iter().any(|(id, _)| id == repository);
        match (told, found) {
            (Some((_, facts)), _) => Ok(facts.clone()),
            (None, Some(model)) => Ok(model.facts.clone()),
            (None, None) if listed => Ok(RepositoryFacts::default()),
            (None, None) => Err(CatalogError::RepositoryNotFound),
        }
    }

    fn gguf_versions(
        &self,
        repository: &RepositoryId,
        most: NonZeroUsize,
    ) -> Result<Vec<RemoteModel>, CatalogError> {
        self.check_reachable()?;
        Ok(self
            .models
            .iter()
            .filter(|model| model.offers(ModelFormat::Gguf))
            .filter(|model| model.facts.quantized_from.as_ref() == Some(repository))
            .take(most.get())
            .cloned()
            .collect())
    }

    fn check_access(&self, repository: &RepositoryId) -> Result<(), CatalogError> {
        self.check_reachable()?;
        let told = self.access.iter().find(|(id, _)| id == repository);
        match told {
            Some((_, access)) => access.map_err(CatalogError::AccessRefused),
            None if self.facts(repository)?.gated => {
                Err(CatalogError::AccessRefused(AccessRefusal::NoToken))
            }
            None => Ok(()),
        }
    }

    fn conversation_memory(
        &self,
        package: &RemotePackage,
    ) -> Result<ConversationMemory, CatalogError> {
        self.check_reachable()?;
        if let Some(error) = &self.memory_failure {
            return Err(error.clone());
        }
        let name = package.package.name();
        let listed = self.files.iter().find(|(id, _)| *id == package.repository);
        if !listed.is_some_and(|(_, files)| files.iter().any(|file| file.name() == name)) {
            return Err(CatalogError::RepositoryNotFound);
        }
        self.memories_read
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(name.to_owned());
        let known = self.conversations.iter().find(|(known, _)| known == name);
        Ok(known.map(|(_, memory)| *memory).unwrap_or_default())
    }

    fn read_header(&self, file: &RemoteFile) -> Result<Option<FileHeader>, CatalogError> {
        self.check_reachable()?;
        self.headers_read
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(file.clone());
        self.headers
            .iter()
            .find(|(known, _)| known == file)
            .map(|(_, header)| header.clone())
            .ok_or(CatalogError::RepositoryNotFound)
    }
}

/// The position a cursor of this catalogue stands for, or the error a
/// real catalogue gives for a cursor it did not make.
fn position_in(cursor: &PageCursor) -> Result<usize, CatalogError> {
    cursor
        .as_str()
        .parse()
        .map_err(|_| CatalogError::Unavailable(format!("unknown cursor {:?}", cursor.as_str())))
}

#[cfg(test)]
mod tests {
    // The rules every catalogue follows, the Hugging Face one included.
    mod contract {
        use crate::contract::model_catalog::CatalogContent;
        use crate::fakes::FakeModelCatalog;

        /// A fake catalogue holding `content`.
        fn holding(content: CatalogContent) -> FakeModelCatalog {
            let models = content
                .repositories
                .iter()
                .map(|repository| repository.model.clone())
                .collect();
            content.repositories.into_iter().fold(
                FakeModelCatalog::with_models(models),
                |catalog, repository| {
                    catalog.with_files(repository.model.repository, repository.files)
                },
            )
        }

        crate::model_catalog_contract!(holding);
    }
}
