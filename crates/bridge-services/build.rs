use std::process::Command;

fn main() {
    println!("cargo:rerun-if-env-changed=BRIDGE_BUILD_ID");
    let build = std::env::var("BRIDGE_BUILD_ID").ok().or_else(|| {
        let git = |args: &[&str]| {
            let output = Command::new("git").args(args).output().ok()?;
            output
                .status
                .success()
                .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        };
        for args in [
            &["rev-parse", "--git-path", "HEAD"][..],
            &["rev-parse", "--symbolic-full-name", "HEAD"][..],
        ] {
            if let Some(reference) = git(args) {
                let path = if reference.starts_with("refs/") {
                    git(&["rev-parse", "--git-path", &reference]).unwrap_or(reference)
                } else {
                    reference
                };
                println!("cargo:rerun-if-changed={path}");
            }
        }
        git(&["rev-parse", "--short=12", "HEAD"])
    });
    if let Some(build) = build.filter(|value| {
        !value.is_empty()
            && value.len() <= 120
            && value
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"_.-+".contains(&c))
    }) {
        println!("cargo:rustc-env=BRIDGE_BUILD_ID={build}");
    }
}
