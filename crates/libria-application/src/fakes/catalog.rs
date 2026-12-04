use libria_domain::{ModelFile, ModelFormat, RemoteModel, RepositoryId};

use crate::ports::{CatalogError, ModelCatalog, Page, PageCursor, PageRequest};

/// A catalogue that holds the models and files a test gives it, in that
/// order, and can be told to fail, so use cases can be tested without a
/// network. Its cursors are the position of the next page's first model.
#[derive(Debug, Default)]
pub struct FakeModelCatalog {
    models: Vec<RemoteModel>,
    files: Vec<(RepositoryId, Vec<ModelFile>)>,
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
