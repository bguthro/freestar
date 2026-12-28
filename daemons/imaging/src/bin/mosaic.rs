// SPDX-License-Identifier: GPL-3.0-or-later
//! `freestar-mosaic ALBUM NAME`: joins the stacked tiles `MyWorks/NAME_tile_*` of a mosaic run into `MyWorks/NAME_mosaic/Stacked_...fit`. A command, not a service.
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let [_, album, name] = args.as_slice() else {
        eprintln!("usage: freestar-mosaic ALBUM NAME");
        return ExitCode::from(2);
    };
    match freestar_imaging::mosaic::compose_album(std::path::Path::new(album), name, None) {
        Ok(saved) => {
            println!("{saved}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("freestar-mosaic: {e}");
            ExitCode::FAILURE
        }
    }
}
