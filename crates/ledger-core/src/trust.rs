//! Document-origin check kept for the future desktop shell.
//!
//! The person app wrapped this in Tauri's `is_trusted(window)` and then required
//! a meditation completion. This product keeps the origin check only. There is
//! no daily unlock.

use url::Url;

pub fn trusted_document_url(url: &Url, expected: &Url) -> bool {
    url.scheme() == expected.scheme()
        && url.host_str() == expected.host_str()
        && url.port_or_known_default() == expected.port_or_known_default()
        && url.username().is_empty()
        && url.password().is_none()
        && matches!(url.path(), "/" | "/index.html")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_document_only() {
        let local = Url::parse("https://tauri.localhost/").unwrap();
        assert!(trusted_document_url(
            &Url::parse("https://tauri.localhost/index.html#workspace").unwrap(),
            &local
        ));
        for source in [
            "https://tauri.localhost/assets/app.js",
            "https://tauri.localhost.evil.invalid/",
            "https://tauri.localhost:8123/",
            "http://tauri.localhost/",
            "https://name@tauri.localhost/",
            "file:///index.html",
        ] {
            assert!(
                !trusted_document_url(&Url::parse(source).unwrap(), &local),
                "{source}"
            );
        }
    }
}
