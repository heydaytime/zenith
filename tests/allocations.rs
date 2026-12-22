use serde_json::Value;
use std::collections::BTreeMap;
use std::error::Error;
use std::path::Path;

#[derive(Debug, Default)]
pub struct Census {
    pub blocks_by_owner: BTreeMap<String, u64>,
    pub zenith_sites: Vec<String>,
}

impl Census {
    pub fn from_profile(profile: &Value) -> Result<Self, Box<dyn Error>> {
        let frames = profile["ftbl"]
            .as_array()
            .ok_or("profile has no frame table")?;
        let points = profile["pps"]
            .as_array()
            .ok_or("profile has no program points")?;
        let mut census = Self::default();
        let mut cache = BTreeMap::new();
        for point in points {
            let blocks = point["tbk"]
                .as_u64()
                .ok_or("program point has no block count")?;
            let stack = point["fs"].as_array().ok_or("program point has no stack")?;
            let mut symbols = Vec::with_capacity(stack.len());
            for index in stack {
                let index = index.as_u64().ok_or("frame index is not a number")?;
                let frame = usize::try_from(index)
                    .ok()
                    .and_then(|index| frames.get(index))
                    .and_then(Value::as_str)
                    .ok_or("frame index is outside the frame table")?;
                symbols.push(frame);
            }
            let owner = owner(&symbols, &mut cache)?;
            if owner.starts_with("zenith") {
                census
                    .zenith_sites
                    .push(format!("{blocks} blocks:\n  {}", symbols.join("\n  ")));
            }
            *census.blocks_by_owner.entry(owner).or_default() += blocks;
        }
        Ok(census)
    }

    pub fn zenith_blocks(&self) -> u64 {
        self.blocks_by_owner
            .iter()
            .filter(|(owner, _)| owner.starts_with("zenith"))
            .map(|(_, blocks)| blocks)
            .sum()
    }
}

fn source_owner(file: &Path) -> Option<String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent()?;
    let local = file
        .strip_prefix(root)
        .ok()
        .or_else(|| file.is_relative().then_some(file));
    if let Some(local) = local {
        let mut parts = local.iter();
        let package = parts.next()?.to_str()?;
        if parts.next()? == "src" {
            return Some(format!("zenith-{package}"));
        }
        return None;
    }
    let package = file
        .ancestors()
        .find(|path| path.file_name().is_some_and(|name| name == "src"))?
        .parent()?
        .file_name()?
        .to_str()?;
    let (name, _) = package.rsplit_once('-')?;
    if matches!(
        name,
        "dhat" | "backtrace" | "smallvec" | "hashbrown" | "arrayvec"
    ) {
        return None;
    }
    Some(name.to_owned())
}

fn resolve(ip: usize) -> Option<String> {
    let mut found = None;
    backtrace::resolve(std::ptr::with_exposed_provenance_mut(ip), |symbol| {
        if found.is_none() {
            found = symbol.filename().and_then(source_owner);
        }
    });
    found
}

fn owner(
    frames: &[&str],
    cache: &mut BTreeMap<usize, Option<String>>,
) -> Result<String, Box<dyn Error>> {
    for frame in frames {
        let Some((address, _)) = frame.split_once(": ") else {
            continue;
        };
        let Some(hex) = address.strip_prefix("0x") else {
            continue;
        };
        let ip = usize::from_str_radix(hex, 16)?;
        if let Some(name) = cache.entry(ip).or_insert_with(|| resolve(ip)) {
            return Ok(name.clone());
        }
    }
    Err(format!(
        "Unattributed allocation. Keep native release line tables and symbols. Stack:\n{}",
        frames.join("\n")
    )
    .into())
}

#[test]
fn stripped_stacks_cannot_pass_as_zero_allocations() {
    let mut cache = BTreeMap::new();
    assert!(owner(&["0x0: __mh_execute_header (???:0:0)"], &mut cache).is_err());
}

#[test]
fn nested_engine_sources_are_distinct_from_the_standard_library() {
    assert_eq!(
        source_owner(Path::new("core/src/texture/mips.rs")).as_deref(),
        Some("zenith-core")
    );
    assert_eq!(
        source_owner(Path::new("/rustc/build/library/core/src/ptr/mod.rs")),
        None
    );
    assert_eq!(
        source_owner(Path::new("/registry/wgpu-core-31.0.1/src/track/texture.rs")).as_deref(),
        Some("wgpu-core")
    );
}
