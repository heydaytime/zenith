use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

pub struct Source {
    pub file: &'static str,
    pub url: &'static str,
    pub sha256: &'static str,
}

pub const NIGHT: Source = Source {
    file: "BlackMarble_2016_3km.jpg",
    url: "https://assets.science.nasa.gov/content/dam/science/esd/eo/images/imagerecords/144000/144898/BlackMarble_2016_3km.jpg",
    sha256: "230aac448ae68c358be433dd518888cccb3a85ccf66f7b44326441c324ad6725",
};

pub const CLOUDS: Source = Source {
    file: "cloud_combined_8192.tif",
    url: "https://web.archive.org/web/20140709060859id_/http://eoimages.gsfc.nasa.gov/images/imagerecords/57000/57747/cloud_combined_8192.tif",
    sha256: "d137775d8966ab8d443fd5126dc6e7ad72072bc1ed50555c5818d221735daf0f",
};

pub const ELEVATION: Source = Source {
    file: "gebco_08_rev_elev_21600x10800.tif",
    url: "https://assets.science.nasa.gov/content/dam/science/esd/eo/images/bmng/topography/gebco_08_rev_elev_21600x10800.tif",
    sha256: "d74416ee4de4b9b2cbc20f25f8975e213a4148f6810d1d60e104a4ed6150dbcf",
};

pub const BATHYMETRY: Source = Source {
    file: "gebco_08_rev_bath_21600x10800.tif",
    url: "https://assets.science.nasa.gov/content/dam/science/esd/eo/images/bmng/bathymetry/gebco_08_rev_bath_21600x10800.tif",
    sha256: "4a860410b3d842969d4a8210f38adac847ac9ae233c69db4b810deed66b26ed2",
};

pub const LAND: Source = Source {
    file: "ne_10m_land.geojson",
    url: "https://raw.githubusercontent.com/nvkelso/natural-earth-vector/v5.1.2/geojson/ne_10m_land.geojson",
    sha256: "1ac90796408bc6ad6911d69448485d3c4dbf2190370080368a09976e1c9f7416",
};

pub const ICE_SHELVES: Source = Source {
    file: "ne_10m_antarctic_ice_shelves_polys.geojson",
    url: "https://raw.githubusercontent.com/nvkelso/natural-earth-vector/v5.1.2/geojson/ne_10m_antarctic_ice_shelves_polys.geojson",
    sha256: "8f9bf62368695f5664b5fcd9bc0e2baea66da295aea014ce0e9cf510f209898d",
};

pub const LAKES: Source = Source {
    file: "ne_10m_lakes.geojson",
    url: "https://raw.githubusercontent.com/nvkelso/natural-earth-vector/v5.1.2/geojson/ne_10m_lakes.geojson",
    sha256: "2d036f53dedec578001c5c30c2959ee7d4eebc1306900fa4367c49929ec8f2d9",
};

pub const ALL: [&Source; 7] = [
    &NIGHT,
    &CLOUDS,
    &ELEVATION,
    &BATHYMETRY,
    &LAND,
    &ICE_SHELVES,
    &LAKES,
];

pub const DAY_TILES: &str = "assets/cache/earth-tiles/21600";
pub const DAY_TILES_SHA256: &str =
    "1aa87901cd91263195bf5d8dcdd42ee9813286627b2b78401ad9d752dac83d88";
pub const DAY_TILE_PX: usize = 900;
pub const DAY_TILE_ROWS: usize = 12;
pub const DAY_TILE_COLS: usize = 24;

const USER_AGENT: &str = "zenith-bake/0.1";

pub fn hex(digest: &[u8]) -> String {
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub fn sha256_file(path: &Path) -> Result<String> {
    let mut file = fs::File::open(path).with_context(|| format!("opening {}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1 << 20];
    loop {
        let read = file
            .read(&mut buffer)
            .with_context(|| format!("reading {}", path.display()))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hex(&hasher.finalize()))
}

pub fn ensure(source: &Source, directory: &Path) -> Result<PathBuf> {
    let path = directory.join(source.file);
    if path.exists() {
        let actual = sha256_file(&path)?;
        if actual != source.sha256 {
            bail!(
                "{} has SHA-256 {actual}, expected {}; delete it to download it again",
                path.display(),
                source.sha256
            );
        }
        return Ok(path);
    }
    eprintln!("downloading {}", source.url);
    let partial = directory.join(format!("{}.part", source.file));
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .user_agent(USER_AGENT)
        .build()
        .into();
    let mut response = agent
        .get(source.url)
        .call()
        .with_context(|| format!("GET {}", source.url))?;
    let mut reader = response.body_mut().with_config().limit(u64::MAX).reader();
    let mut file =
        fs::File::create(&partial).with_context(|| format!("creating {}", partial.display()))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1 << 20];
    let mut total = 0u64;
    loop {
        let read = reader
            .read(&mut buffer)
            .with_context(|| format!("reading the body of {}", source.url))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        file.write_all(&buffer[..read])
            .with_context(|| format!("writing {}", partial.display()))?;
        total += read as u64;
    }
    file.sync_all()
        .with_context(|| format!("flushing {}", partial.display()))?;
    let actual = hex(&hasher.finalize());
    if actual != source.sha256 {
        fs::remove_file(&partial).with_context(|| format!("removing {}", partial.display()))?;
        bail!(
            "{} ({total} bytes) has SHA-256 {actual}, expected {}",
            source.url,
            source.sha256
        );
    }
    fs::rename(&partial, &path).with_context(|| format!("moving {}", path.display()))?;
    Ok(path)
}
