use std::io::Write;
use std::process::ExitCode;

use zenith_scenes::{AnyScene, NAMES};
use zenith_view::{View, ViewError, run};

const HOSTED: [&str; 3] = ["magazine", "library", "diorama"];
const FIRST: [&str; 5] = ["pool", "pottery", "planet", "atlas", "nebula"];

#[derive(Debug, thiserror::Error)]
enum MainError {
    #[error("{0}")]
    Usage(String),
    #[error(transparent)]
    View(#[from] ViewError),
}

fn scenes() -> Vec<String> {
    let mut names: Vec<String> = NAMES
        .iter()
        .filter(|name| !HOSTED.contains(name))
        .map(|name| (*name).to_owned())
        .collect();
    names.sort_by_key(|name| {
        FIRST
            .iter()
            .position(|first| first == name)
            .unwrap_or(FIRST.len())
    });
    names
}

fn usage() -> String {
    format!(
        "usage: zenith-view [SCENE] [--size WxH] [--cmd NAME[=A,B,...]]...\nscenes: {}\nkeys: 1 to 9 switch scenes, Escape quits; drag, scroll and pinch move the camera",
        scenes().join(", ")
    )
}

fn parse<T: std::str::FromStr>(flag: &str, value: &str) -> Result<T, MainError> {
    value
        .parse()
        .map_err(|_| MainError::Usage(format!("{flag}: cannot parse `{value}`\n{}", usage())))
}

fn command(value: &str) -> Result<(String, Vec<f32>), MainError> {
    let (name, list) = value.split_once('=').unwrap_or((value, ""));
    let arguments = list
        .split(',')
        .filter(|item| !item.is_empty())
        .map(|item| parse("--cmd", item))
        .collect::<Result<Vec<f32>, MainError>>()?;
    Ok((name.to_owned(), arguments))
}

fn view(mut arguments: impl Iterator<Item = String>) -> Result<View, MainError> {
    let mut view = View::new("Zenith");
    view.scenes = scenes();
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--help" | "-h" => return Err(MainError::Usage(usage())),
            "--size" | "--cmd" => {
                let value = arguments.next().ok_or_else(|| {
                    MainError::Usage(format!("{argument} needs a value\n{}", usage()))
                })?;
                if argument == "--cmd" {
                    view.commands.push(command(&value)?);
                } else {
                    let (width, height) = value.split_once('x').ok_or_else(|| {
                        MainError::Usage(format!("--size expects WxH\n{}", usage()))
                    })?;
                    view.size = (parse("--size", width)?, parse("--size", height)?);
                }
            }
            name => {
                let index = view
                    .scenes
                    .iter()
                    .position(|scene| scene == name)
                    .ok_or_else(|| {
                        MainError::Usage(format!("no scene or flag `{name}`\n{}", usage()))
                    })?;
                let first = view.scenes.remove(index);
                view.scenes.insert(0, first);
            }
        }
    }
    Ok(view)
}

fn main() -> ExitCode {
    let result = view(std::env::args().skip(1))
        .and_then(|view| run(view, AnyScene::create).map_err(MainError::from));
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let _ignored = writeln!(std::io::stderr(), "zenith-view: {error}");
            ExitCode::FAILURE
        }
    }
}
