use anyhow::Result;

fn main() -> Result<()> {
    let target_family = std::env::var("CARGO_CFG_TARGET_FAMILY")?;

    // As in the other crates that touch the disk: the app turns `local_fs` on for itself in its
    // own build script, which does not reach this crate's feature, so without this the kitty
    // graphics file, temporary file and shared memory transmissions were refused on desktop.
    if target_family != "wasm" {
        println!("cargo:rustc-cfg=feature=\"local_fs\"");
    }

    Ok(())
}
