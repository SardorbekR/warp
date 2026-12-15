use anyhow::Result;
use objc2_foundation::{NSBundle, NSString};

/// Apple Developer Team ID used for code signing and validation.
pub const APPLE_TEAM_ID: &str = "2BBY89MBSN";

/// Get the path to the macOS `.app` bundle.
pub fn get_bundle_path() -> Result<String> {
    let bundle = NSBundle::mainBundle();
    let path = bundle.bundlePath();
    Ok(path.to_string())
}

/// Get the main bundle's `CFBundleVersion` string.
pub fn get_bundle_version() -> Option<String> {
    let bundle = NSBundle::mainBundle();
    let version = bundle.objectForInfoDictionaryKey(&NSString::from_str("CFBundleVersion"))?;
    let version = version.downcast::<NSString>().ok()?;
    Some(version.to_string())
}
