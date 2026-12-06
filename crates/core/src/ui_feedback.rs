use crate::comments::{self, Anchor};
use crate::docs::{self, Doc, Scope};
use crate::{Error, Home, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::ErrorKind;

pub const NAME: &str = "ui-feedback";
const MARKER: &str = "viewer-feedback";
const DOCUMENT: &str = "---\ntitle: UI feedback\ntype: viewer-feedback\n---\n\nComments on the viewer appear here. Send open comments to agents when ready.\n";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiTarget {
    pub route: String,
    pub label: String,
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub item: String,
    #[serde(default)]
    pub tab: String,
}

impl UiTarget {
    pub fn validate(&self) -> Result<()> {
        let name = |s: &str| docs::check_part(s).is_ok();
        // A stored target is a bare path, never an address that parse would
        // shorten to one.
        let page = docs::Route::parse(&self.route)
            .ok()
            .filter(|route| route.path() == self.route);
        let sheet = matches!(page, Some(docs::Route::Sheet { .. }));
        if page.is_none()
            || self.route.len() > 512
            || !(self.tab.is_empty() || sheet && name(&self.tab))
            || self.tab.len() > 128
            || self.label.trim().is_empty()
            || self.label.chars().count() > 160
            || self.key.len() > 256
            || self.item.len() > 512
            || [&self.label, &self.key, &self.item]
                .iter()
                .any(|s| s.chars().any(char::is_control))
        {
            return Err(Error::invalid("invalid viewer target"));
        }
        Ok(())
    }

    pub fn page(&self) -> String {
        if self.tab.is_empty() {
            self.route.clone()
        } else {
            format!("{}?tab={}", self.route, self.tab)
        }
    }
}

pub fn is_queue(doc: &Doc) -> bool {
    doc.name == NAME && doc.meta.get("type").is_some_and(|kind| kind == MARKER)
}

fn occupied() -> Error {
    Error::conflict(
        "The name ui-feedback is occupied. Move the existing document or comments before saving UI feedback.",
    )
}

pub fn queue(home: &Home) -> Result<Option<Doc>> {
    let dir = docs::docs_dir(home, Scope::User)?;
    if !docs::real_dir(&dir)? {
        return Ok(None);
    }
    let entries = docs::entry_names(&dir)?;
    // A flat doc or comment log of that name is left from before every doc
    // was a folder. `az docs fold` moves it into the folder.
    let flat = ["ui-feedback.md", "ui-feedback.comments"];
    for name in std::iter::once(NAME).chain(flat) {
        docs::case_twin(name, entries.iter().map(String::as_str))?;
    }
    if entries.iter().any(|name| flat.contains(&name.as_str())) {
        return Err(occupied());
    }
    if !entries.iter().any(|name| name == NAME) {
        return Ok(None);
    }
    let doc = docs::find(home, Scope::User, NAME).map_err(|_| occupied())?;
    let comments = doc.comments_dir();
    if !is_queue(&doc)
        || std::fs::symlink_metadata(&comments).is_ok() && !docs::real_dir(&comments)?
    {
        return Err(occupied());
    }
    Ok(Some(doc))
}

pub fn save(
    home: &Home,
    id: &str,
    author: &str,
    body: &str,
    mut target: UiTarget,
) -> Result<String> {
    comments::check_id(id).map_err(|_| Error::invalid("invalid submission id"))?;
    target.label = target.label.trim().to_owned();
    target.validate()?;
    if body.trim().is_empty() {
        return Err(Error::invalid("a comment needs a text"));
    }
    let dir = docs::docs_dir(home, Scope::User)?;
    docs::real_dir(&dir)?;
    fs::create_dir_all(&dir)?;
    let lock = fs::File::open(&dir)?;
    lock.lock()?;
    let doc = match queue(home)? {
        Some(doc) => doc,
        None => {
            let folder = dir.join(NAME);
            match fs::create_dir(&folder) {
                Ok(()) => (),
                Err(e) if e.kind() == ErrorKind::AlreadyExists => return Err(occupied()),
                Err(e) => return Err(e.into()),
            }
            match crate::fs_util::create_atomic(&folder.join(docs::INDEX), DOCUMENT.as_bytes()) {
                Ok(()) => (),
                Err(e) if e.kind() == ErrorKind::AlreadyExists => (),
                Err(e) => return Err(e.into()),
            }
            queue(home)?.ok_or_else(occupied)?
        }
    };
    comments::add_anchored(
        &doc.comments_dir(),
        id,
        author,
        "",
        body,
        Anchor {
            ui_target: Some(Box::new(target)),
            ..Anchor::default()
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(route: &str, tab: &str) -> UiTarget {
        UiTarget {
            route: route.to_string(),
            label: "Search docs".to_string(),
            key: String::new(),
            item: String::new(),
            tab: tab.to_string(),
        }
    }

    #[test]
    fn a_target_names_one_page_of_the_web_view_as_a_bare_path() {
        let long = format!("/p/myapp/docs/{}", "a".repeat(500));
        for route in [
            "/",
            "/search",
            "/ui-feedback",
            "/p/myapp",
            "/u/docs/plan",
            "/p/myapp/docs/plan",
            "/p/myapp/sheets/runs",
            "/p/my.app_1-x/docs/v1.2",
        ] {
            assert!(target(route, "").validate().is_ok(), "{route}");
        }
        for route in [
            "",
            "search",
            "/search/",
            "/p/myapp/",
            "/p",
            "/p/",
            "/u/docs",
            "/u/docs/",
            "/u/sheets/plan",
            "/p/myapp/pages/x",
            "/p/myapp/docs",
            "/p/myapp/docs/plan/",
            "/p/myapp/docs/plan/extra",
            "/p/../docs/plan",
            "/p/myapp/docs/..",
            "/p/.hidden/docs/plan",
            "/p//docs/plan",
            "/p/my%20app",
            "/?q=x",
            "/#top",
            "/p/myapp/docs/plan?x=1",
            "https://other.invalid",
            "https://other.invalid/p/myapp",
            "//other.invalid/p/myapp",
            &long,
        ] {
            assert!(target(route, "").validate().is_err(), "{route:?}");
        }
    }

    #[test]
    fn only_a_sheet_target_takes_a_tab() {
        assert!(target("/p/myapp/sheets/runs", "first").validate().is_ok());
        assert!(target("/p/myapp/sheets/runs", "..").validate().is_err());
        assert!(
            target("/p/myapp/sheets/runs", &"t".repeat(129))
                .validate()
                .is_err()
        );
        assert!(target("/p/myapp/docs/plan", "first").validate().is_err());
        assert!(target("/", "first").validate().is_err());
    }
}
