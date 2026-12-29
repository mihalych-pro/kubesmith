//! Facts read from the generated OpenAPI document of the kubeconfig schema.
//!
//! The reader takes only the parts that the core needs. Serde skips all other keys, so a new
//! property or a new extension in the generated file needs no change here.

use std::collections::BTreeMap;

use serde::Deserialize;

/// Separator between a property path and an enum value in a help path.
const ENUM_SEPARATOR: &str = ".enum.";

/// The facts of the schema that the help and the editors use.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct SchemaFacts {
    /// Every path that needs help: the property paths and the
    /// `<Component>.<property>.enum.<value>` paths.
    pub(super) help_paths: Vec<String>,
    /// The property paths with `x-kubesmith-secret: true`.
    pub(super) secret_paths: Vec<String>,
    /// The `x-kubesmith-mutually-exclusive` groups, by component name.
    pub(super) exclusive_groups: BTreeMap<String, Vec<Vec<String>>>,
}

#[derive(Deserialize)]
struct OpenApiDocument {
    components: Components,
}

#[derive(Deserialize)]
struct Components {
    schemas: BTreeMap<String, ComponentSchema>,
}

#[derive(Deserialize)]
struct ComponentSchema {
    #[serde(default)]
    properties: BTreeMap<String, PropertySchema>,
    #[serde(default, rename = "x-kubesmith-mutually-exclusive")]
    mutually_exclusive: Vec<Vec<String>>,
}

#[derive(Deserialize)]
struct PropertySchema {
    #[serde(default, rename = "enum")]
    values: Vec<String>,
    #[serde(default, rename = "x-kubesmith-secret")]
    secret: bool,
}

/// Read the schema facts from the text of an OpenAPI document.
pub(super) fn read_schema(text: &str) -> Result<SchemaFacts, serde_saphyr::Error> {
    let document: OpenApiDocument = serde_saphyr::from_str(text)?;
    Ok(collect_facts(document))
}

/// Collect the facts of all components. Components and properties come in name order.
fn collect_facts(document: OpenApiDocument) -> SchemaFacts {
    let mut facts = SchemaFacts::default();
    for (component_name, component) in document.components.schemas {
        for (property_name, property) in component.properties {
            let path = format!("{component_name}.{property_name}");
            if property.secret {
                facts.secret_paths.push(path.clone());
            }
            facts.help_paths.push(path.clone());
            for value in &property.values {
                facts
                    .help_paths
                    .push(format!("{path}{ENUM_SEPARATOR}{value}"));
            }
        }
        if !component.mutually_exclusive.is_empty() {
            facts
                .exclusive_groups
                .insert(component_name, component.mutually_exclusive);
        }
    }
    facts
}

#[cfg(test)]
mod tests {
    use super::*;

    const SMALL_SCHEMA: &str = r"
openapi: 3.1.2
info:
  title: test
  version: v1
components:
  schemas:
    Exec:
      properties:
        mode:
          type: string
          enum: [Never, Always]
        command:
          type: string
      x-kubesmith-unknown-extension: 1
    Auth:
      properties:
        token:
          type: string
          x-kubesmith-secret: true
        user:
          type: string
          x-kubesmith-secret: false
      x-kubesmith-mutually-exclusive:
        - [token, user]
";

    #[test]
    fn help_paths_add_one_path_per_enum_value() {
        let facts = read_schema(SMALL_SCHEMA).unwrap();
        assert_eq!(
            facts.help_paths,
            [
                "Auth.token",
                "Auth.user",
                "Exec.command",
                "Exec.mode",
                "Exec.mode.enum.Never",
                "Exec.mode.enum.Always",
            ]
        );
    }

    #[test]
    fn secret_paths_hold_only_properties_marked_true() {
        let facts = read_schema(SMALL_SCHEMA).unwrap();
        assert_eq!(facts.secret_paths, ["Auth.token"]);
    }

    #[test]
    fn exclusive_groups_hold_only_components_with_groups() {
        let facts = read_schema(SMALL_SCHEMA).unwrap();
        let expected = BTreeMap::from([(
            "Auth".to_owned(),
            vec![vec!["token".to_owned(), "user".to_owned()]],
        )]);
        assert_eq!(facts.exclusive_groups, expected);
    }

    #[test]
    fn a_component_without_properties_gives_no_paths() {
        let facts =
            read_schema("components:\n  schemas:\n    Empty:\n      type: object\n").unwrap();
        assert_eq!(facts, SchemaFacts::default());
    }

    #[test]
    fn a_document_without_components_is_an_error() {
        assert!(read_schema("openapi: 3.1.2\n").is_err());
    }
}
