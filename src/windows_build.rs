//! Historical WSL 2 selection parser regression; no compiler transport.
use anyhow::{bail, Result};

fn require_wsl2(list: &str, distribution: &str) -> Result<()> {
    let clean = list.replace('\0', "");
    let matches: Vec<_> = clean
        .lines()
        .filter_map(|line| {
            let line = line.trim().trim_start_matches('*').trim();
            let suffix = line.strip_prefix(distribution)?;
            if !suffix.starts_with(char::is_whitespace) {
                return None;
            }
            suffix.split_whitespace().last()
        })
        .collect();
    if matches != ["2"] {
        bail!("selected compiler distribution must exist exactly once and use WSL 2");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selected_distribution_requires_an_unambiguous_version_two_row() {
        require_wsl2(
            " NAME STATE VERSION\n* Ubuntu Running 2\n Other Stopped 1",
            "Ubuntu",
        )
        .unwrap();
        require_wsl2(
            &"Ubuntu Running 2"
                .chars()
                .flat_map(|c| [c, '\0'])
                .collect::<String>(),
            "Ubuntu",
        )
        .unwrap();
        for listing in [
            "Ubuntu Running 1",
            "Ubuntu-other Running 2",
            "Ubuntu Running 2\nUbuntu Stopped 2",
            "Ubuntu Running",
            "",
        ] {
            assert!(require_wsl2(listing, "Ubuntu").is_err());
        }
    }
}
