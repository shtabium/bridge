//! Read-only authority probe; explicit launch never terminates existing work.
use bridge_codex::cdp::{list_targets, main_target};
use bridge_platform::{discover, launch, verify_listener};
fn run() -> Result<(), String> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [mode] if mode == "--discover" => {
            println!(
                "{}",
                serde_json::to_string_pretty(&discover()?)
                    .map_err(|_| "Discovery encoding failed")?
            );
            Ok(())
        }
        [mode, port] if mode == "--targets" || mode == "--launch" => {
            let port: u16 = port
                .parse()
                .map_err(|_| "Expected a numeric nonzero loopback port")?;
            if port == 0 {
                return Err("Zero port is invalid".into());
            }
            let installations = discover()?;
            if installations.len() != 1 {
                return Err("Expected exactly one registered official Desktop installation".into());
            }
            let installation = &installations[0];
            if mode == "--launch" {
                let pid = launch(installation, port)?;
                println!(
                    "{{\"launch_pid\":{pid},\"listener_verified\":false,\"desktop_certified\":false}}"
                );
                return Ok(());
            }
            let authority = verify_listener(installation, port)?;
            let target = main_target(&list_targets(&authority)?, &authority)?;
            println!("{}",serde_json::to_string_pretty(&serde_json::json!({"package_version":installation.package_version,"listener_owner_pid":authority.owner_pid,"main_target":target,"engine_mutations_enabled":false,"desktop_certified":false})).map_err(|_|"Probe encoding failed")?);
            Ok(())
        }
        _ => Err("Usage: bridge-desktop-probe --discover | --targets PORT | --launch PORT".into()),
    }
}
fn main() {
    if let Err(error) = run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}
