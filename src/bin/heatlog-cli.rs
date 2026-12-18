//! Placeholder for the command line tool, removed in v0.6.1. Releases keep
//! publishing it because v0.6.0's updater only offers a release that has a
//! heatlog-cli.exe, and v0.6.0's uninstaller runs `heatlog-cli.exe undo --all`
//! to put back the Windows settings heatlog changed. Drop it once nobody
//! updates from v0.6.0 any more.

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args == ["undo", "--all"] {
        return heatlog::tweaks::undo_all();
    }
    eprintln!("heatlog's command line tool was removed in v0.6.1. Use heatlog.exe instead.");
    std::process::exit(2);
}
