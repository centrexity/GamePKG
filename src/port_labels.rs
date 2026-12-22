//! Presentation aliases only. Never used for verification, identity, or package selection.
use std::{collections::HashMap, sync::OnceLock};

pub fn title<'a>(id: &str, original: &'a str) -> &'a str {
    static LABELS: OnceLock<HashMap<String, String>> = OnceLock::new();
    LABELS
        .get_or_init(|| {
            serde_json::from_str(include_str!("port_names.json"))
                .expect("valid bundled port labels")
        })
        .get(id)
        .map(String::as_str)
        .unwrap_or(original)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn port_label_preserves_original_identity() {
        assert_eq!(title("com.gamepkg.doom", "com.gamepkg.doom"), "PC - DOOM");
        assert_eq!(
            title("com.pokemon.yellow.gamepkg.native", "Pokemon"),
            "GB - Pokemon Yellow"
        );
        assert_eq!(
            title("com.other.doom", "Third-party title"),
            "Third-party title"
        );
        assert_eq!(
            title("com.gamepkg.sonic-the-hedgehog", "Sonic"),
            "GEN - Sonic the Hedgehog"
        );
    }
}
