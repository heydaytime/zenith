use std::collections::HashSet;
use std::fmt::Write;

const MATERIAL_MAPS: &str = "material_sampler";
const DECLARES: [&str; 6] = ["fn", "struct", "const", "override", "alias", "var"];

fn words(source: &str) -> impl Iterator<Item = (&str, bool)> {
    let mut rest = source;
    std::iter::from_fn(move || {
        let first = rest.chars().next()?;
        let inside = |letter: char| letter.is_alphanumeric() || letter == '_';
        let length = if inside(first) {
            rest.find(|letter| !inside(letter)).unwrap_or(rest.len())
        } else {
            first.len_utf8()
        };
        let (word, after) = rest.split_at(length);
        rest = after;
        Some((word, inside(first) && !first.is_numeric()))
    })
}

fn declared(source: &str) -> HashSet<&str> {
    let mut names = HashSet::new();
    let (mut depth, mut declares, mut inside) = (0_i32, false, 0_i32);
    for (word, named) in words(source) {
        match word {
            "{" => depth += 1,
            "}" => depth -= 1,
            "<" if declares => inside += 1,
            ">" if declares => inside -= 1,
            _ if named && declares && inside == 0 => {
                names.insert(word);
                declares = false;
            }
            _ if depth == 0 && DECLARES.contains(&word) => declares = true,
            _ => {}
        }
    }
    names
}

fn renamed(source: &str, tail: &str, out: &mut String) {
    let names = declared(source);
    let mut member = false;
    for (word, named) in words(source) {
        out.push_str(word);
        if named && !member && names.contains(word) {
            out.push_str(tail);
        }
        member = word == "." || (member && word.trim().is_empty());
    }
    out.push('\n');
}

pub(crate) fn runs_at_hits(program: &str) -> bool {
    !program.contains(MATERIAL_MAPS)
}

pub(crate) fn hit_programs(programs: &[String]) -> String {
    let (mut sources, mut cases) = (String::new(), String::new());
    for (index, program) in programs.iter().enumerate() {
        if runs_at_hits(program) {
            renamed(program, &format!("_at_hit_{index}"), &mut sources);
            let _ = write!(
                cases,
                "case {}u: {{ return program_surface_at_hit_{index}(in, start); }} ",
                index + 1
            );
        }
    }
    format!(
        "{sources}const HIT_PROGRAMS: bool = {};\nfn program_at(which: u32, in: MeshOut, start: Surface) -> Surface {{ switch which {{ {cases}default: {{ return start; }} }} }}",
        !cases.is_empty()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shaders::{BOUNCE, NO_PROGRAM, traced_parts};
    use zenith_core::shader::check_traced;

    const STRIPES: &str = "const EDGE: f32 = 0.5;\nstruct Band { edge: f32 }\nfn ease(x: f32) -> Band { return Band(smoothstep(EDGE, 1.0, x)); }\nfn program_surface(in: MeshOut, start: Surface) -> Surface { var out = start; out.coat = ease(in.local.x).edge; return out; }";

    #[test]
    fn programs_that_share_names_fit_in_one_shader() {
        let hits = hit_programs(&[STRIPES.to_owned(), STRIPES.to_owned()]);
        let mut parts = traced_parts(BOUNCE).to_vec();
        parts.extend([STRIPES, &hits]);
        check_traced("two programs", &[&parts.join("\n")]).unwrap();
        assert!(hits.contains("fn ease_at_hit_1(x: f32) -> Band_at_hit_1"));
        assert!(hits.contains(").edge;"));
    }

    #[test]
    fn a_program_that_reads_its_maps_is_left_out() {
        let mapped = format!("{NO_PROGRAM} fn a() {{ let b = material_sampler; }}");
        let hits = hit_programs(&[mapped]);
        assert!(hits.starts_with("const HIT_PROGRAMS: bool = false;"));
    }
}
