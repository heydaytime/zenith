#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum MountError {
    #[error("mount `{prefix}` is listed twice")]
    Duplicate { prefix: String },
    #[error("mount `{prefix}` has an empty url")]
    EmptyUrl { prefix: String },
    #[error("no mount serves `{path}`")]
    Unmounted { path: String },
}

const LOADED_AS_IS: [&str; 5] = ["/", "https:", "http:", "blob:", "data:"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mounts {
    longest_first: Vec<(String, String)>,
}

impl Mounts {
    pub fn new(mut pairs: Vec<(String, String)>) -> Result<Self, MountError> {
        if let Some((prefix, _)) = pairs.iter().find(|(_, url)| url.is_empty()) {
            return Err(MountError::EmptyUrl {
                prefix: prefix.clone(),
            });
        }
        pairs.sort_by(|(a, _), (b, _)| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
        if let Some(pair) = pairs.windows(2).find(|pair| pair[0].0 == pair[1].0) {
            return Err(MountError::Duplicate {
                prefix: pair[0].0.clone(),
            });
        }
        Ok(Self {
            longest_first: pairs,
        })
    }

    pub fn url(&self, path: &str) -> Result<String, MountError> {
        if LOADED_AS_IS.iter().any(|start| path.starts_with(start)) {
            return Ok(path.to_owned());
        }
        self.longest_first
            .iter()
            .find_map(|(prefix, url)| {
                path.strip_prefix(prefix.as_str())
                    .map(|rest| format!("{url}{rest}"))
            })
            .ok_or_else(|| MountError::Unmounted {
                path: path.to_owned(),
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mounts(pairs: &[(&str, &str)]) -> Result<Mounts, MountError> {
        Mounts::new(
            pairs
                .iter()
                .map(|(prefix, url)| ((*prefix).to_owned(), (*url).to_owned()))
                .collect(),
        )
    }

    #[test]
    fn the_longest_prefix_serves_a_path_whatever_the_listed_order() -> Result<(), MountError> {
        let site = mounts(&[
            ("", "/zenith/assets/"),
            ("cache/earth-tiles/", "/earth/tiles/v1/"),
        ])?;
        assert_eq!(
            site.url("cache/earth-tiles/3/4/5.webp")?,
            "/earth/tiles/v1/3/4/5.webp"
        );
        assert_eq!(
            site.url("cache/earth/day-2k.webp")?,
            "/zenith/assets/cache/earth/day-2k.webp"
        );
        Ok(())
    }

    #[test]
    fn rooted_paths_and_urls_load_as_they_are() -> Result<(), MountError> {
        let demo = mounts(&[("", "assets/")])?;
        for path in [
            "/probe.png",
            "https://example.com/a.png",
            "blob:https://example.com/1",
            "data:image/png;base64,AA",
        ] {
            assert_eq!(demo.url(path)?, path);
        }
        Ok(())
    }

    #[test]
    fn a_path_no_mount_serves_is_an_error() -> Result<(), MountError> {
        let tiles = mounts(&[("cache/earth-tiles/", "/earth/tiles/")])?;
        assert_eq!(
            tiles.url("cache/earth/day.webp"),
            Err(MountError::Unmounted {
                path: "cache/earth/day.webp".to_owned()
            })
        );
        Ok(())
    }

    #[test]
    fn duplicate_prefixes_and_empty_urls_are_refused() {
        assert_eq!(
            mounts(&[("a/", "x/"), ("a/", "y/")]),
            Err(MountError::Duplicate {
                prefix: "a/".to_owned()
            })
        );
        assert_eq!(
            mounts(&[("a/", "")]),
            Err(MountError::EmptyUrl {
                prefix: "a/".to_owned()
            })
        );
    }
}
