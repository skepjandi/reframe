//! The JSON Schema of the project file, generated from the types that read it. It describes the
//! shape; [`Project::validate`](crate::Project::validate) checks more (limits, references).

use std::borrow::Cow;

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde_json::Value;

use crate::color::Rgba;
use crate::project::{FORMAT_VERSION, Project};
use crate::property::PropertyPath;

/// The schema of a `project.json` in the current format. Older files are upgraded when they are
/// opened and have no schema.
pub fn project_schema() -> Value {
    let mut schema = schemars::schema_for!(Project);
    schema.insert(
        "title".into(),
        format!("Reframe project, format {FORMAT_VERSION}").into(),
    );
    // The published file must not depend on how the program around it was built.
    let mut schema = schema.to_value();
    schema.sort_all_objects();
    schema
}

impl JsonSchema for Rgba {
    fn schema_name() -> Cow<'static, str> {
        "Rgba".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "description": "A colour as #RRGGBB or #RRGGBBAA (sRGB). A role of the brand kit after it, as in `#FFCC00FF accent`, makes it follow the kit.",
            "type": "string",
            "pattern": "^#([0-9A-Fa-f]{6}|[0-9A-Fa-f]{8})( (background|surface|text|muted|accent))?$",
        })
    }
}

impl JsonSchema for PropertyPath {
    fn schema_name() -> Cow<'static, str> {
        "PropertyPath".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "description": "A property that takes keyframes, for example transform.scale_x.",
            "type": "string",
            "pattern": "^(opacity|transform\\.[a-z_.]+|audio\\.(volume|pan)|adjust\\.[a-z_]+\
                        |mask\\.[a-z_]+|text\\.color|effect\\.[0-9]+\\..+|node\\.[0-9]+\\.[a-z_.]+)$",
        })
    }
}
