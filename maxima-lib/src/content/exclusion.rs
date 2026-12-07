use crate::util::native::{NativeError, maxima_dir};
use globset::{Glob, GlobSet, GlobSetBuilder};
use log::{error, info, warn};
use std::fs::File;
use std::io::{BufRead, BufReader};

pub fn get_exclusion_list(slug: &str) -> Result<GlobSet, NativeError> {
    let mut builder = GlobSetBuilder::new();

    let filepath = maxima_dir()?.join("exclude").join(slug);
    info!("Loading exclusion file from {}", filepath.display());

    let file = match File::open(&filepath) {
        Ok(file) => file,
        Err(error) => {
            warn!("Exclusion file not found: {}", filepath.display());
            return Err(error.into());
        }
    };

    let reader = BufReader::new(file);
    for line in reader.lines().flatten() {
        let entry = line.trim();
        if !entry.is_empty() && !entry.starts_with('#') {
            if let Ok(g) = Glob::new(entry) {
                builder.add(g);
            } else {
                warn!("Invalid glob pattern '{}' in {}", entry, filepath.display());
            }
        }
    }

    match builder.build() {
        Ok(glob_set) => Ok(glob_set),
        Err(error) => {
            error!("Failed to build glob because of {}", error);
            Err(error.into())
        }
    }
}
