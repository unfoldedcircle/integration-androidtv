//! Who made the TV and what it is called (design D7 of the change adb-helper): what decides how
//! an input is shown ([`input_method`](crate::core::input_method)).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.
//!
//! The query prints two properties of Android, each after its name:
//!
//! ```text
//! manufacturer TPV
//! model 2021/22 Philips UHD Android TV
//! ```
//!
//! The TV tells its model also when it opens the connection
//! ([`SystemDescription::model`](crate::SystemDescription::model)), but not its manufacturer.

use super::{QUERY_OUTPUT_LIMIT, Query, text};

/// Asks for the manufacturer and the model.
pub const QUERY: Query = Query {
    name: "product",
    command: "echo \"manufacturer $(getprop ro.product.manufacturer)\"; \
              echo \"model $(getprop ro.product.model)\"",
    output: QUERY_OUTPUT_LIMIT,
};

/// The manufacturer and the model of a TV, as it tells them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Product {
    /// `ro.product.manufacturer`. It can be the maker of the set and not its brand.
    pub manufacturer: Option<String>,
    /// `ro.product.model`: not the name on the box.
    pub model: Option<String>,
    /// Whether a text was cut.
    pub truncated: bool,
}

impl Product {
    /// What a caller knows from another source, for example the Android TV Remote connection. An
    /// empty text is not known.
    #[must_use]
    pub fn new(manufacturer: &str, model: &str) -> Self {
        let mut truncated = false;
        Self {
            manufacturer: text(manufacturer, &mut truncated),
            model: text(model, &mut truncated),
            truncated,
        }
    }
}

/// Reads the output of [`QUERY`]. `None` if it holds neither line. A property the TV does not have
/// is empty.
#[must_use]
pub fn parse(output: &str) -> Option<Product> {
    let value = |name: &str| {
        output.lines().find_map(|line| {
            let value = line.trim().strip_prefix(name)?;
            (value.is_empty() || value.starts_with(' ')).then_some(value)
        })
    };
    let (manufacturer, model) = (value("manufacturer"), value("model"));
    (manufacturer.is_some() || model.is_some())
        .then(|| Product::new(manufacturer.unwrap_or_default(), model.unwrap_or_default()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_manufacturer_and_the_model() {
        let output = "manufacturer TPV\nmodel 2021/22 Philips UHD Android TV\n";
        assert_eq!(
            parse(output),
            Some(Product::new("TPV", "2021/22 Philips UHD Android TV"))
        );
        assert_eq!(
            parse("manufacturer Sony\r\nmodel BRAVIA 4K VH2\r\n"),
            Some(Product::new("Sony", "BRAVIA 4K VH2"))
        );
    }

    #[test]
    fn a_property_the_tv_does_not_have_is_not_known() {
        let product = parse("manufacturer \nmodel A TV\n").expect("recognised");
        assert_eq!(product.manufacturer, None);
        assert_eq!(product.model.as_deref(), Some("A TV"));
        assert_eq!(parse("manufacturer\nmodel\n"), Some(Product::default()));
    }

    #[test]
    fn another_output_is_not_recognised() {
        for output in ["", "sh: getprop: not found\n", "models 5\n"] {
            assert_eq!(parse(output), None, "{output:?}");
        }
    }

    #[test]
    fn a_long_text_is_cut_and_told() {
        let product = Product::new(&"x".repeat(1000), "");
        assert_eq!(product.manufacturer, Some("x".repeat(200)));
        assert!(product.truncated);
    }
}
