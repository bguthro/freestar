//! Prints the focus measure (median half-flux diameter, stars) of each FITS frame named on the command line, as one JSON line each.
//! For the on-sky check of `focus::measure` against sub-frames saved at known focuser positions: `cargo run --release --example focus_frames -- FRAME...`

use freestar_imaging::focus::measure;
use freestar_solver::fits::read_frame;
use std::path::Path;

fn main() {
    for path in std::env::args().skip(1) {
        let name = Path::new(&path).file_name().and_then(|n| n.to_str()).unwrap_or("?").to_string();
        match read_frame(Path::new(&path)).map(|f| measure(&f)) {
            Ok(Some(m)) => println!("{{\"file\":\"{name}\",\"hfd\":{:.3},\"stars\":{}}}", m.hfd, m.stars),
            Ok(None) => println!("{{\"file\":\"{name}\",\"hfd\":null,\"stars\":0}}"),
            Err(_) => println!("{{\"file\":\"{name}\",\"error\":\"unreadable\"}}"),
        }
    }
}
