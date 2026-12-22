use anyhow::{Context, Result, bail};
use rayon::prelude::*;
use serde_json::Value;
use std::fs;
use std::path::Path;

const BAND_ROWS: usize = 32;
const MAX_LAKE_RANK: i64 = 5;
const LAKE_CLASSES: [&str; 2] = ["Lake", "Reservoir"];

type Ring = Vec<(f64, f64)>;

pub fn read_rings(path: &Path, keep: fn(&Value) -> Result<bool>) -> Result<Vec<Ring>> {
    let text = fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let document: Value =
        serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
    let features = document["features"]
        .as_array()
        .with_context(|| format!("{} has no features array", path.display()))?;
    let mut rings = Vec::new();
    for feature in features {
        if !keep(&feature["properties"])? {
            continue;
        }
        let geometry = &feature["geometry"];
        let coordinates = &geometry["coordinates"];
        match geometry["type"].as_str() {
            Some("Polygon") => polygon_rings(coordinates, &mut rings)?,
            Some("MultiPolygon") => {
                let polygons = coordinates
                    .as_array()
                    .context("a MultiPolygon without coordinates")?;
                for polygon in polygons {
                    polygon_rings(polygon, &mut rings)?;
                }
            }
            other => bail!("{}: unexpected geometry {other:?}", path.display()),
        }
    }
    Ok(rings)
}

fn polygon_rings(polygon: &Value, rings: &mut Vec<Ring>) -> Result<()> {
    for ring in polygon.as_array().context("a Polygon without rings")? {
        let points = ring
            .as_array()
            .context("a ring without points")?
            .iter()
            .map(|point| {
                let longitude = point[0].as_f64().context("a point without a longitude")?;
                let latitude = point[1].as_f64().context("a point without a latitude")?;
                Ok((longitude, latitude))
            })
            .collect::<Result<Ring>>()?;
        rings.push(points);
    }
    Ok(())
}

pub fn every_feature(_: &Value) -> Result<bool> {
    Ok(true)
}

pub fn large_lake(properties: &Value) -> Result<bool> {
    let rank = properties["scalerank"]
        .as_i64()
        .context("a lake without a scalerank")?;
    let class = properties["featurecla"]
        .as_str()
        .context("a lake without a featurecla")?;
    Ok(rank <= MAX_LAKE_RANK && LAKE_CLASSES.contains(&class))
}

struct Edge {
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
}

pub fn rasterize(rings: &[Ring], width: usize, height: usize) -> Vec<u8> {
    let to_x = |longitude: f64| (longitude + 180.0) / 360.0 * width as f64;
    let to_y = |latitude: f64| (90.0 - latitude) / 180.0 * height as f64;
    let mut edges = Vec::new();
    for ring in rings {
        for pair in ring.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            if a.1 != b.1 {
                edges.push(Edge {
                    x0: to_x(a.0),
                    y0: to_y(a.1),
                    x1: to_x(b.0),
                    y1: to_y(b.1),
                });
            }
        }
        if let (Some(&first), Some(&last)) = (ring.first(), ring.last())
            && first != last
            && first.1 != last.1
        {
            edges.push(Edge {
                x0: to_x(last.0),
                y0: to_y(last.1),
                x1: to_x(first.0),
                y1: to_y(first.1),
            });
        }
    }
    let bands = height.div_ceil(BAND_ROWS);
    let mut band_edges: Vec<Vec<usize>> = vec![Vec::new(); bands];
    for (index, edge) in edges.iter().enumerate() {
        let top = edge.y0.min(edge.y1).max(0.0) as usize / BAND_ROWS;
        let bottom = (edge.y0.max(edge.y1).max(0.0) as usize / BAND_ROWS).min(bands - 1);
        for band in band_edges.iter_mut().take(bottom + 1).skip(top) {
            band.push(index);
        }
    }
    let mut mask = vec![0u8; width * height];
    mask.par_chunks_mut(width * BAND_ROWS)
        .zip(band_edges.par_iter())
        .enumerate()
        .for_each(|(band, (rows, members))| {
            let mut crossings = Vec::new();
            for (offset, row) in rows.chunks_mut(width).enumerate() {
                let y = (band * BAND_ROWS + offset) as f64 + 0.5;
                crossings.clear();
                for &index in members {
                    let edge = &edges[index];
                    if (edge.y0 <= y) != (edge.y1 <= y) {
                        let t = (y - edge.y0) / (edge.y1 - edge.y0);
                        crossings.push(edge.x0 + t * (edge.x1 - edge.x0));
                    }
                }
                crossings.sort_by(f64::total_cmp);
                for [start, stop] in crossings.as_chunks::<2>().0 {
                    let first = (start - 0.5).ceil().max(0.0) as usize;
                    let end = ((stop - 0.5).ceil().max(0.0) as usize).min(width);
                    for cell in row.iter_mut().take(end).skip(first) {
                        *cell = 1;
                    }
                }
            }
        });
    mask
}
