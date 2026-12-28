pub mod client;
pub mod models;
pub mod sync;
pub mod transcode;

#[cfg(test)]
pub mod fake;

/// The name and system every call states: a Plex account lists this install, and announces a new
/// one, under the last ones it was sent.
pub(crate) fn identify(request: ureq::Request, client_id: &str) -> ureq::Request {
    let platform = match std::env::consts::OS {
        "macos" => "macOS",
        "ios" => "iOS",
        "tvos" => "tvOS",
        other => other,
    };
    request
        .set("X-Plex-Client-Identifier", client_id)
        .set("X-Plex-Product", "Lexis")
        .set("X-Plex-Version", env!("CARGO_PKG_VERSION"))
        .set("X-Plex-Platform", platform)
        .set("X-Plex-Device", platform)
        .set("X-Plex-Device-Name", "Lexis")
}
