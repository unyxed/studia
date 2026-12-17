//! UI-independent Studia domain and application services.
//!
//! GPUI code belongs in the binary and future `ui` modules, not in this core.

pub const APP_NAME: &str = "Studia";
pub const SCHEMA_VERSION: u32 = 1;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn application_identity_is_stable() {
        assert_eq!(APP_NAME, "Studia");
        assert_eq!(SCHEMA_VERSION, 1);
    }
}
