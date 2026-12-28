//! Tells the program which commit it was made from, and gives it its icon.

fn main() {
    println!("cargo:rerun-if-changed=../../.git/logs/HEAD");
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git").args(args).output().ok().filter(|o| o.status.success())?;
        Some(String::from_utf8(out.stdout).ok()?.trim().to_owned())
    };
    let made = git(&["log", "-1", "--format=%h of %cd", "--date=format:%Y-%m-%d %H:%M"]);
    println!("cargo:rustc-env=VOXSPIRE_COMMIT={}", made.unwrap_or("unknown".into()));
    println!("cargo:rerun-if-changed=voxspire.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|o| o == "windows") {
        let mut r = winresource::WindowsResource::new();
        r.set_icon("voxspire.ico").set("FileDescription", "Voxspire Minecraft server").set("ProductName", "Voxspire");
        // Only looks, so a computer without the tool for it still gets a working program.
        if let Err(e) = r.compile() {
            println!("cargo:warning=no icon: {e}");
        }
    }
}
