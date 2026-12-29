//! The commands of kubesmith. Each command is a plain function with a serializable result.
//! A command that can fail returns `Result<T, AppError>`.

use serde::Serialize;

mod workspace;

pub use workspace::*;

/// Product name that `app_info` returns.
const PRODUCT_NAME: &str = "kubesmith";

/// The name and the version of this build.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct AppInfo {
    // The fields have plain comments, not doc comments.
    // ts-rs copies field doc comments into the TypeScript file with trailing spaces.
    // Product name.
    pub name: String,
    // Version of the build, from `kubesmith_core::VERSION`.
    pub version: String,
}

/// Return the product name and the version of this build.
pub fn app_info() -> AppInfo {
    AppInfo {
        name: PRODUCT_NAME.to_owned(),
        version: kubesmith_core::VERSION.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn app_info_serializes_to_camel_case_json() {
        let info = AppInfo {
            name: "kubesmith".to_owned(),
            version: "1.2.3".to_owned(),
        };
        let value = serde_json::to_value(&info).expect("AppInfo serializes");
        assert_eq!(value, json!({ "name": "kubesmith", "version": "1.2.3" }));
    }
}
