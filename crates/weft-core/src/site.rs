//! Weft's site: where the web app is, the GitHub App that signs people in
//! there, and the key its word is checked with. Built in, so that nothing on
//! the machine can name another. A build to try changes with names its own,
//! by `WEFT_SITE`, `WEFT_SITE_GITHUB` and `WEFT_SITE_KEY` when it is compiled.

/// The site's origin, with no path and no slash at its end.
pub const ORIGIN: &str = built(option_env!("WEFT_SITE"), "https://weft.getfab7.com");

/// The client id of its GitHub App: public.
pub const GITHUB_CLIENT: &str = built(option_env!("WEFT_SITE_GITHUB"), "Iv23liun7wYzjax5d6p3");

/// Its public key, Ed25519 in base64url. The private half is the site's.
pub const KEY: &str =
    built(option_env!("WEFT_SITE_KEY"), "Wv894MwG4Iu2RQmFq0oo43N32BK5PykMJ2FBmiOQt2g");

const fn built(own: Option<&'static str>, weft: &'static str) -> &'static str {
    match own {
        Some(own) => own,
        None => weft,
    }
}

/// The site as a person reads it: its name alone.
pub fn name() -> &'static str {
    ORIGIN.trim_start_matches("https://")
}

#[cfg(test)]
mod tests {
    /// A build that names no site of its own has Weft's, which the web app
    /// that people use is at.
    #[test]
    fn a_build_that_names_no_site_has_wefts_own() {
        assert_eq!(super::built(None, "https://a"), "https://a");
        assert_eq!(super::built(Some("https://b"), "https://a"), "https://b");
        assert!(super::ORIGIN.starts_with("https://") && !super::ORIGIN.ends_with('/'));
        assert!(!super::name().contains('/'));
    }
}
