use libria_domain::{ModelFormat, RemoteModel};

use crate::ApplicationError;
use crate::ports::{ModelCatalog, Page, PageRequest};

/// Use case: the user looks for models to download, by name, in one
/// format or in any. Gives one page of the repositories whose name
/// contains `text` (all of them when it is blank) and that offer a model
/// in `format` (any format LibrIA loads when it is `None`); the page's
/// cursor asks for the next one. Spaces around `text` are ignored.
pub fn search_models(
    catalog: &dyn ModelCatalog,
    text: &str,
    format: Option<ModelFormat>,
    page: &PageRequest,
) -> Result<Page<RemoteModel>, ApplicationError> {
    Ok(catalog.search(text.trim(), format, page)?)
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroUsize;

    use libria_domain::RepositoryId;

    use super::*;
    use crate::fakes::FakeModelCatalog;
    use crate::ports::{CatalogError, PageCursor};

    fn model(id: &str) -> RemoteModel {
        RemoteModel {
            repository: RepositoryId::new(id).unwrap(),
            licence: Some("apache-2.0".to_owned()),
            downloads: 1_000,
            gated: false,
            formats: vec![ModelFormat::Gguf],
            safetensors_architecture: None,
            gguf_architecture: None,
        }
    }

    /// A catalogue of five Qwen repositories and one Llama, in this order.
    fn catalog() -> FakeModelCatalog {
        FakeModelCatalog::with_models(vec![
            model("Qwen/Qwen2.5-0.5B-Instruct-GGUF"),
            model("Qwen/Qwen2.5-1.5B-Instruct-GGUF"),
            model("bartowski/Llama-3.2-3B-Instruct-GGUF"),
            model("Qwen/Qwen2.5-3B-Instruct-GGUF"),
            model("Qwen/Qwen2.5-7B-Instruct-GGUF"),
            model("unsloth/Qwen3-8B-GGUF"),
        ])
    }

    fn first_page(size: usize) -> PageRequest {
        PageRequest {
            size: NonZeroUsize::new(size).unwrap(),
            after: None,
        }
    }

    fn ids(page: &Page<RemoteModel>) -> Vec<&str> {
        page.items
            .iter()
            .map(|model| model.repository.as_str())
            .collect()
    }

    /// Every page of a search, following the cursors from the first.
    fn every_page(catalog: &FakeModelCatalog, text: &str, size: usize) -> Vec<Page<RemoteModel>> {
        let mut pages = Vec::new();
        let mut request = first_page(size);
        loop {
            let page = search_models(catalog, text, None, &request).unwrap();
            let next = page.next.clone();
            pages.push(page);
            match next {
                Some(cursor) => request.after = Some(cursor),
                None => return pages,
            }
        }
    }

    #[test]
    fn the_first_page_holds_at_most_the_page_size_and_a_cursor_to_the_next() {
        let page = search_models(&catalog(), "qwen", None, &first_page(2)).unwrap();

        assert_eq!(
            ids(&page),
            [
                "Qwen/Qwen2.5-0.5B-Instruct-GGUF",
                "Qwen/Qwen2.5-1.5B-Instruct-GGUF"
            ]
        );
        assert!(page.next.is_some());
    }

    #[test]
    fn following_the_cursors_gives_every_match_once_in_order_and_the_last_page_has_no_cursor() {
        let pages = every_page(&catalog(), "qwen", 2);

        let sizes: Vec<_> = pages.iter().map(|page| page.items.len()).collect();
        let all: Vec<_> = pages.iter().flat_map(ids).collect();
        assert_eq!(sizes, [2, 2, 1]);
        assert_eq!(
            all,
            [
                "Qwen/Qwen2.5-0.5B-Instruct-GGUF",
                "Qwen/Qwen2.5-1.5B-Instruct-GGUF",
                "Qwen/Qwen2.5-3B-Instruct-GGUF",
                "Qwen/Qwen2.5-7B-Instruct-GGUF",
                "unsloth/Qwen3-8B-GGUF",
            ]
        );
        assert_eq!(pages.last().unwrap().next, None);
    }

    #[test]
    fn when_the_matches_fill_the_last_page_exactly_no_empty_page_follows() {
        let pages = every_page(&catalog(), "qwen", 5);

        assert_eq!(pages.len(), 1);
        assert_eq!(pages[0].items.len(), 5);
    }

    #[test]
    fn a_page_larger_than_the_matches_holds_them_all_without_a_cursor() {
        let page = search_models(&catalog(), "llama", None, &first_page(10)).unwrap();

        assert_eq!(ids(&page), ["bartowski/Llama-3.2-3B-Instruct-GGUF"]);
        assert_eq!(page.next, None);
    }

    #[test]
    fn the_search_ignores_case_and_outer_spaces() {
        let page = search_models(&catalog(), "  LLAMA \n", None, &first_page(10)).unwrap();

        assert_eq!(ids(&page), ["bartowski/Llama-3.2-3B-Instruct-GGUF"]);
    }

    #[test]
    fn a_blank_search_lists_every_model() {
        let all: Vec<_> = every_page(&catalog(), "  ", 4)
            .iter()
            .map(|page| page.items.len())
            .collect();

        assert_eq!(all, [4, 2]);
    }

    #[test]
    fn a_search_that_matches_nothing_gives_an_empty_last_page() {
        let page = search_models(&catalog(), "mistral", None, &first_page(10)).unwrap();

        assert_eq!(page.items, vec![]);
        assert_eq!(page.next, None);
    }

    #[test]
    fn a_search_in_one_format_lists_only_the_repositories_offering_it() {
        let mut safetensors = model("Qwen/Qwen2.5-0.5B-Instruct");
        safetensors.formats = vec![ModelFormat::Safetensors];
        let catalog = FakeModelCatalog::with_models(vec![
            model("Qwen/Qwen2.5-0.5B-Instruct-GGUF"),
            safetensors,
        ]);

        let page = search_models(
            &catalog,
            "qwen",
            Some(ModelFormat::Safetensors),
            &first_page(10),
        )
        .unwrap();

        assert_eq!(ids(&page), ["Qwen/Qwen2.5-0.5B-Instruct"]);
    }

    #[test]
    fn a_cursor_the_catalogue_did_not_make_is_refused() {
        let request = PageRequest {
            after: Some(PageCursor::new("not a cursor")),
            ..first_page(2)
        };

        assert!(matches!(
            search_models(&catalog(), "qwen", None, &request),
            Err(ApplicationError::Catalog(CatalogError::Unavailable(_)))
        ));
    }

    #[test]
    fn a_catalogue_that_cannot_be_reached_is_reported() {
        let failure = CatalogError::Unavailable("no network".to_owned());
        let catalog = FakeModelCatalog::failing(failure.clone());

        assert_eq!(
            search_models(&catalog, "qwen", None, &first_page(2)),
            Err(ApplicationError::Catalog(failure))
        );
    }
}
