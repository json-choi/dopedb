//! Suggestions while typing SQL, from the tables of the database the tab belongs to.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use dopedb_core::app::Catalog;
use dopedb_core::catalog::Outline;
use dopedb_core::complete::{self, Kind};
use dopedb_core::safety::Dialect;
use gpui_kit::component::input::{CompletionProvider, Rope, RopeExt as _};
use gpui_kit::{App, AppContext as _, Result, Task, Window};
use lsp_types::{
    CompletionContext, CompletionItem, CompletionItemKind, CompletionResponse, CompletionTextEdit,
    InsertReplaceEdit, Range,
};

/// What the suggestions of one editor are made from. The tab fills in the catalog
/// once it is there.
#[derive(Clone)]
pub struct Completions(Rc<RefCell<(Dialect, Option<Arc<Catalog>>)>>);

impl Completions {
    pub fn new(dialect: Dialect) -> Self {
        Self(Rc::new(RefCell::new((dialect, None))))
    }

    pub fn use_catalog(&self, dialect: Dialect, catalog: Option<Arc<Catalog>>) {
        *self.0.borrow_mut() = (dialect, catalog);
    }
}

impl CompletionProvider for Completions {
    fn completions(
        &self,
        text: &Rope,
        offset: usize,
        _: CompletionContext,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<Result<CompletionResponse>> {
        let text = text.clone();
        let (dialect, catalog) = self.0.borrow().clone();
        cx.background_spawn(async move {
            let nothing = Outline::default();
            let outline = catalog
                .as_ref()
                .map_or(&nothing, |catalog| &catalog.outline);
            let found = complete::suggest(&text.to_string(), offset, outline, dialect);
            let replace = Range::new(
                text.offset_to_position(found.replace.start),
                text.offset_to_position(found.replace.end),
            );
            let items = found.items.into_iter().enumerate().map(|(index, item)| {
                CompletionItem {
                    label: item.label,
                    kind: Some(match item.kind {
                        Kind::Column => CompletionItemKind::FIELD,
                        Kind::Table => CompletionItemKind::CLASS,
                        Kind::Schema => CompletionItemKind::MODULE,
                        Kind::Keyword => CompletionItemKind::KEYWORD,
                    }),
                    detail: Some(item.detail).filter(|detail| !detail.is_empty()),
                    // They come in the right order already.
                    sort_text: Some(format!("{index:04}")),
                    text_edit: Some(CompletionTextEdit::InsertAndReplace(InsertReplaceEdit {
                        new_text: item.insert,
                        insert: replace,
                        replace,
                    })),
                    ..CompletionItem::default()
                }
            });
            Ok(CompletionResponse::Array(items.collect()))
        })
    }

    fn is_completion_trigger(&self, _: usize, new_text: &str, _: &mut App) -> bool {
        // Where nothing useful can follow, the core has no suggestions.
        !new_text.is_empty() && !new_text.ends_with(['\n', ';', ')'])
    }
}
