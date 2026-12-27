//! Scans a path without the UI: `cargo run --release --example scan -- /Applications`

use stana_lib::{platform, scan, tree::ROOT};
use std::{path::PathBuf, sync::atomic::AtomicBool, time::Instant};

fn main() -> Result<(), String> {
    let Some(path) = std::env::args_os().nth(1).map(PathBuf::from) else {
        for v in platform::list_volumes()? {
            println!("{v:?}");
        }
        return Ok(());
    };
    let started = Instant::now();
    let outcome = scan::scan(&path, "root", &AtomicBool::new(false), |_| {})?.expect("never cancelled");
    let elapsed = started.elapsed();
    let view = outcome.tree.view(ROOT, 6, 0.0015).expect("root exists");
    for c in view.children.iter().take(20) {
        println!("{:>16} {:>9} files  {}", c.size, c.files, c.name);
    }
    println!(
        "{} bytes, {} files, {} arcs, {} unreadable folders in {elapsed:.2?}",
        view.size, view.files, view.arcs.len(), outcome.unreadable
    );
    Ok(())
}
