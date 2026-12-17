//! The `driver.json` the driver presents, shared by the build script and the driver.
//!
//! The Remote installs a driver from the archive's `driver.json` and, once the driver runs, takes
//! its identifier and name from the driver's `get_driver_metadata` answer. Both have to agree, so
//! the build writes the identifier and name of the archive into the `driver.json` the driver
//! embeds, the same way `tools/package.sh` writes them into the archive's copy.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

/// The `driver.json` of the build: `json` with `driver_id` set to `id` and `name` set to the
/// English `name`, as `tools/package.sh` does, when they are given and not empty. Without them,
/// `json` as it is.
///
/// # Errors
///
/// When `json` is not a JSON object.
pub fn effective(json: &str, id: Option<&str>, name: Option<&str>) -> Result<String, String> {
    let id = id.map(str::trim).filter(|v| !v.is_empty());
    let name = name.map(str::trim).filter(|v| !v.is_empty());
    if id.is_none() && name.is_none() {
        return Ok(json.to_owned());
    }
    let mut value: serde_json::Value =
        serde_json::from_str(json).map_err(|e| format!("driver.json is not JSON: {e}"))?;
    let object = value
        .as_object_mut()
        .ok_or_else(|| "driver.json is not a JSON object".to_owned())?;
    if let Some(id) = id {
        object.insert("driver_id".to_owned(), serde_json::Value::from(id));
    }
    if let Some(name) = name {
        object.insert("name".to_owned(), serde_json::json!({ "en": name }));
    }
    serde_json::to_string_pretty(&value).map_err(|e| format!("driver.json cannot be written: {e}"))
}

#[cfg(test)]
mod tests {
    use super::effective;

    const JSON: &str = r#"{"driver_id": "androidtv", "name": {"en": "Android TV", "de": "Android TV"}, "version": "0.0.0"}"#;

    #[test]
    fn without_id_and_name_the_file_stays_as_it_is() {
        assert_eq!(effective(JSON, None, None), Ok(JSON.to_owned()));
        assert_eq!(effective(JSON, Some(" "), Some("")), Ok(JSON.to_owned()));
    }

    #[test]
    fn the_preview_gets_the_identifier_and_name_of_its_archive() {
        let json =
            effective(JSON, Some("androidtv_rs"), Some("Android TV (Preview)")).expect("json");
        let value: serde_json::Value = serde_json::from_str(&json).expect("valid");
        assert_eq!(value["driver_id"], "androidtv_rs");
        assert_eq!(
            value["name"],
            serde_json::json!({ "en": "Android TV (Preview)" })
        );
        assert_eq!(value["version"], "0.0.0", "the rest stays");
    }

    #[test]
    fn a_file_that_is_not_an_object_is_refused() {
        assert!(effective("[]", Some("x"), None).is_err());
        assert!(effective("not json", Some("x"), None).is_err());
    }
}
