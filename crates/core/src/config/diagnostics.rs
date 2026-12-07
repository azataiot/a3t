use crate::Error;
use jsonschema::{ValidationError, error::ValidationErrorKind};
use serde_json::Value;
use std::path::Path;

pub(super) fn syntax(path: &Path, source: &str, error: toml::de::Error) -> Error {
    let offset = error.span().map_or(0, |span| span.start.min(source.len()));
    let prefix = &source[..source.floor_char_boundary(offset)];
    let line = prefix.bytes().filter(|&b| b == b'\n').count() + 1;
    let column = prefix.rsplit('\n').next().unwrap_or("").chars().count() + 1;
    Error::invalid(format!("{}:{line}:{column}: invalid TOML", path.display()))
}

pub(super) fn constraint(path: &Path, schema: &Value, error: &ValidationError<'_>) -> Error {
    let field = error.instance_path().as_str();
    let rule = schema.pointer(error.schema_path().as_str());
    let detail = match error.kind() {
        ValidationErrorKind::AnyOf { context } => {
            if let Some(child) = context
                .iter()
                .flatten()
                .find(|e| e.instance_path().as_str().len() > field.len())
            {
                return constraint(path, schema, child);
            }
            format!("expected one of {}", rule.unwrap_or(&Value::Null))
        }
        ValidationErrorKind::Enum { options }
            if field == "/version" && error.instance().is_i64() =>
        {
            format!(
                "unsupported version {}; supported versions: {options}",
                error.instance()
            )
        }
        ValidationErrorKind::Required { property } => format!("missing required field {property}"),
        ValidationErrorKind::AdditionalProperties { unexpected } => {
            format!("unknown field(s): {}", unexpected.join(", "))
        }
        kind => format!(
            "expected {} {}",
            kind.keyword(),
            rule.unwrap_or(&Value::Null)
        ),
    };
    if field.is_empty() {
        Error::invalid(format!("{}: {detail}", path.display()))
    } else {
        Error::invalid(format!("{}: {field}: {detail}", path.display()))
    }
}
