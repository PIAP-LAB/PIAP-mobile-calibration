/// GitHub repository owner used for auto-update checks.
pub const GITHUB_OWNER: &str = "PIAP-LAB";

/// GitHub repository name used for auto-update checks.
pub const GITHUB_REPO: &str = "PIAP-mobile-callibration";

/// Current application semantic version from `Cargo.toml`.
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Maximum rows allowed in a generated step error table to keep mobile rendering responsive.
pub const MAX_TABLE_ROWS: usize = 500;

/// Returns the GitHub Releases API endpoint for the latest release.
pub fn latest_release_api_url() -> String {
    format!(
        "https://api.github.com/repos/{}/{}/releases/latest",
        GITHUB_OWNER, GITHUB_REPO
    )
}

/// Returns the web URL for the repository's GitHub Releases page.
pub fn releases_page_url() -> String {
    format!(
        "https://github.com/{}/{}/releases",
        GITHUB_OWNER, GITHUB_REPO
    )
}
