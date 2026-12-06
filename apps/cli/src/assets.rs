use axum::http::{HeaderMap, header};
use axum::response::{IntoResponse, Response};
use flate2::Compression;
use flate2::write::GzEncoder;
use sha2::{Digest, Sha256};
use std::io::Write;
use std::sync::LazyLock;

const CSS_TYPE: &str = "text/css; charset=utf-8";
const JS_TYPE: &str = "text/javascript; charset=utf-8";
const IMMUTABLE: &str = "public, max-age=31536000, immutable";

pub(crate) struct StaticAsset {
    pub href: String,
    content_type: &'static str,
    raw: &'static [u8],
    gzip: Vec<u8>,
}

impl StaticAsset {
    fn new(name: &str, ext: &str, content_type: &'static str, raw: &'static str) -> Self {
        let digest = Sha256::digest(raw.as_bytes());
        let mut hash = String::with_capacity(12);
        for byte in &digest[..6] {
            use std::fmt::Write as _;
            let _ = write!(&mut hash, "{byte:02x}");
        }
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        let gzip = if encoder.write_all(raw.as_bytes()).is_ok() {
            encoder.finish().unwrap_or_default()
        } else {
            Vec::new()
        };
        Self {
            href: format!("/assets/{name}-{hash}.{ext}"),
            content_type,
            raw: raw.as_bytes(),
            gzip,
        }
    }

    pub(crate) fn serve(&'static self, headers: &HeaderMap) -> Response {
        if !self.gzip.is_empty() && accepts_gzip(headers) {
            (
                [
                    (header::CONTENT_TYPE, self.content_type),
                    (header::CONTENT_ENCODING, "gzip"),
                    (header::VARY, "Accept-Encoding"),
                    (header::CACHE_CONTROL, IMMUTABLE),
                    (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
                ],
                self.gzip.as_slice(),
            )
                .into_response()
        } else {
            (
                [
                    (header::CONTENT_TYPE, self.content_type),
                    (header::VARY, "Accept-Encoding"),
                    (header::CACHE_CONTROL, IMMUTABLE),
                    (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
                ],
                self.raw,
            )
                .into_response()
        }
    }
}

pub(crate) fn accepts_gzip(headers: &HeaderMap) -> bool {
    let mut allowed = false;
    for value in headers.get_all(header::ACCEPT_ENCODING) {
        let Ok(text) = value.to_str() else {
            continue;
        };
        for part in text.split(',') {
            let mut segs = part.split(';');
            let enc = segs.next().unwrap_or("").trim();
            if !enc.eq_ignore_ascii_case("gzip") {
                continue;
            }
            let mut q_valid = true;
            for param in segs {
                let trimmed = param.trim();
                if let Some(q) = trimmed
                    .strip_prefix("q=")
                    .or_else(|| trimmed.strip_prefix("Q="))
                {
                    let parsed = q.trim().parse::<f32>().ok();
                    if !parsed.is_some_and(|v| v.is_finite() && v > 0.0) {
                        q_valid = false;
                    }
                }
            }
            if !q_valid {
                return false;
            }
            allowed = true;
        }
    }
    allowed
}

pub(crate) static STYLE: LazyLock<StaticAsset> = LazyLock::new(|| {
    StaticAsset::new(
        "style",
        "css",
        CSS_TYPE,
        include_str!("../templates/style.css"),
    )
});

pub(crate) static BASE_JS: LazyLock<StaticAsset> =
    LazyLock::new(|| StaticAsset::new("base", "js", JS_TYPE, include_str!("../templates/base.js")));

pub(crate) static UI_FEEDBACK_JS: LazyLock<StaticAsset> = LazyLock::new(|| {
    StaticAsset::new(
        "ui-feedback",
        "js",
        JS_TYPE,
        include_str!("../templates/ui-feedback.js"),
    )
});

pub(crate) static INSPECTOR_JS: LazyLock<StaticAsset> = LazyLock::new(|| {
    StaticAsset::new(
        "inspector",
        "js",
        JS_TYPE,
        include_str!("../templates/inspector.js"),
    )
});

pub(crate) static DOC_JS: LazyLock<StaticAsset> =
    LazyLock::new(|| StaticAsset::new("doc", "js", JS_TYPE, include_str!("../templates/doc.js")));

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_gzip_respects_q_values_and_repeated_headers() {
        let mut h = HeaderMap::new();
        h.insert(header::ACCEPT_ENCODING, "br, gzip".parse().unwrap());
        assert!(accepts_gzip(&h));

        h.insert(header::ACCEPT_ENCODING, "gzip;q=0.5".parse().unwrap());
        assert!(accepts_gzip(&h));

        for rejected in [
            "gzip;q=0",
            "gzip;q=-1",
            "gzip;q=bad",
            "gzip;q=NaN",
            "br, deflate",
        ] {
            h.insert(header::ACCEPT_ENCODING, rejected.parse().unwrap());
            assert!(!accepts_gzip(&h), "{rejected}");
        }

        h.clear();
        h.append(header::ACCEPT_ENCODING, "br".parse().unwrap());
        h.append(header::ACCEPT_ENCODING, "gzip".parse().unwrap());
        assert!(accepts_gzip(&h));

        h.append(header::ACCEPT_ENCODING, "gzip;q=0".parse().unwrap());
        assert!(!accepts_gzip(&h));
    }

    #[test]
    fn static_assets_have_distinct_content_hashed_urls() {
        for asset in [
            &*STYLE,
            &*BASE_JS,
            &*UI_FEEDBACK_JS,
            &*INSPECTOR_JS,
            &*DOC_JS,
        ] {
            assert!(asset.href.starts_with("/assets/"), "{}", asset.href);
            assert!(!asset.raw.is_empty(), "{}", asset.href);
            assert!(!asset.gzip.is_empty(), "{}", asset.href);
        }
    }
}
