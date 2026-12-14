//! Composing a roll: which sections a new camera, a family roll or a section roll rebuilds.

use crate::random::draw::{self, Draw, lerp};
use crate::random::sections::{self, Part};
use crate::random::tuning::{self, Archetype};
use crate::random::{Band, Family, Ranges, Scope, Section, describe, naming};
use crate::{Camera, Preset};

/// The sections a roll rebuilds, each with the parts it must take.
type Plan = Vec<(Section, Vec<Part>)>;

/// Rolls a new camera; see [`crate::random::roll`].
pub(crate) fn roll(camera: &Camera, seed: u64, scope: Scope, band: Band) -> Preset {
    let ranges = Ranges::new(camera);
    let severity = draw::severity(seed, band);
    let mut compose = Draw::new(draw::stream_seed(seed, "random.compose"), severity, band);
    let plan = match scope {
        Scope::All => whole(&mut compose),
        Scope::Family(family) => family_plan(&mut compose, family, 0),
    };
    let mut preset = Preset::new(camera.info.name.clone());
    preset.seed = seed;
    apply(&plan, &ranges, camera, seed, severity, band, &mut preset);
    let name = naming::draw(seed, severity);
    preset.description = Some(describe(&preset, &name));
    preset
}

/// Rebuilds a family's sections; see [`crate::random::roll_family`].
pub(crate) fn roll_family(
    preset: &Preset,
    camera: &Camera,
    family: Family,
    band: Band,
    seed: u64,
) -> Preset {
    let ranges = Ranges::new(camera);
    let severity = draw::severity(seed, band);
    let mut preset = preset.clone();
    let matrix = sections::colour_matrix(&preset);
    for &section in family.sections() {
        section.clear(&mut preset);
    }
    let outside = Section::ALL
        .iter()
        .filter(|section| section.compounds() && section.is_set(&preset))
        .count();
    let mut compose = Draw::new(draw::stream_seed(seed, "random.compose"), severity, band);
    let plan = family_plan(&mut compose, family, outside);
    apply(&plan, &ranges, camera, seed, severity, band, &mut preset);
    sections::keep_colour_matrix(&mut preset, matrix);
    preset
}

/// Rebuilds one section; see [`crate::random::roll_section`].
pub(crate) fn roll_section(
    preset: &Preset,
    camera: &Camera,
    section: Section,
    band: Band,
    seed: u64,
) -> Preset {
    let ranges = Ranges::new(camera);
    let severity = draw::severity(seed, band);
    let mut preset = preset.clone();
    apply(
        &[(section, Vec::new())],
        &ranges,
        camera,
        seed,
        severity,
        band,
        &mut preset,
    );
    preset
}

/// Rolls every section of `plan` into `preset`, each from its own stream.
fn apply(
    plan: &[(Section, Vec<Part>)],
    ranges: &Ranges,
    camera: &Camera,
    seed: u64,
    severity: f64,
    band: Band,
    preset: &mut Preset,
) {
    // In the order of `Section::ALL`, so a section that reads another finds it rolled:
    // the reclock reads the rail that feeds its oscillator. Each section draws from its
    // own stream, so the order changes no other value.
    let mut plan: Vec<&(Section, Vec<Part>)> = plan.iter().collect();
    plan.sort_by_key(|(section, _)| Section::ALL.iter().position(|s| s == section));
    for (section, parts) in plan {
        let stream = draw::stream_seed(seed, &format!("random.{}", section.name()));
        let mut draw = Draw::new(stream, severity, band);
        sections::roll(*section, ranges, camera, &mut draw, parts, preset);
    }
}

/// How many compounding sections `plan` holds.
fn compounding(plan: &Plan) -> usize {
    plan.iter()
        .filter(|(section, _)| section.compounds())
        .count()
}

/// Adds `section` with `parts` to `plan` if the cap allows; merges its parts if present.
fn add(plan: &mut Plan, section: Section, parts: &[Part], cap: usize) -> bool {
    if let Some((_, existing)) = plan.iter_mut().find(|(s, _)| *s == section) {
        for part in parts {
            if !existing.contains(part) {
                existing.push(*part);
            }
        }
        return true;
    }
    if section.compounds() && compounding(plan) >= cap {
        return false;
    }
    plan.push((section, parts.to_vec()));
    true
}

/// Adds an archetype's core sections to `plan`, shuffled first if the story says so.
fn add_core(plan: &mut Plan, archetype: &Archetype, draw: &mut Draw, cap: usize) {
    let mut core: Vec<(Section, &[Part])> = archetype.core.to_vec();
    if archetype.shuffle {
        draw.shuffle(&mut core);
    }
    for (section, parts) in core {
        add(plan, section, parts, cap);
    }
}

/// The archetype of a whole-camera roll; see [`crate::random::story`].
pub(crate) fn story(seed: u64, band: Band) -> &'static str {
    let severity = draw::severity(seed, band);
    let mut compose = Draw::new(draw::stream_seed(seed, "random.compose"), severity, band);
    let (_, first, _) = opening(&mut compose);
    tuning::ARCHETYPES[first].name
}

/// The first draws of a whole-camera roll: the sections it aims for, its archetype, the weights.
fn opening(draw: &mut Draw) -> (usize, usize, Vec<(usize, f64)>) {
    let target = draw.count(tuning::SECTIONS);
    let stories: Vec<(usize, f64)> = tuning::ARCHETYPES
        .iter()
        .enumerate()
        .map(|(index, archetype)| (index, archetype.weight))
        .collect();
    let first = draw.weighted(&stories);
    (target, first, stories)
}

/// The plan of a whole-camera roll: an archetype, maybe a second, then guests.
fn whole(draw: &mut Draw) -> Plan {
    let severity = draw.severity();
    let cap = tuning::compound_cap(severity);
    let (target, first, stories) = opening(draw);
    let mut plan = Plan::new();
    add_core(&mut plan, &tuning::ARCHETYPES[first], draw, cap);
    if severity >= tuning::MIX_SEVERITY {
        let reach = (severity - tuning::MIX_SEVERITY) / (1.0 - tuning::MIX_SEVERITY);
        if draw.chance(lerp(tuning::MIX_CHANCE, reach)) {
            let others: Vec<(usize, f64)> = stories
                .iter()
                .copied()
                .filter(|&(index, _)| index != first)
                .collect();
            let second = draw.weighted(&others);
            add_core(&mut plan, &tuning::ARCHETYPES[second], draw, cap);
        }
    }
    let mut guests: Vec<Section> = tuning::ARCHETYPES[first].guests.to_vec();
    draw.shuffle(&mut guests);
    let mut rest: Vec<Section> = Section::ALL
        .into_iter()
        .filter(|section| !guests.contains(section))
        .collect();
    draw.shuffle(&mut rest);
    for section in guests.into_iter().chain(rest) {
        if plan.len() >= target {
            break;
        }
        if plan.iter().any(|(s, _)| *s == section) {
            continue;
        }
        add(&mut plan, section, &[], cap);
    }
    plan
}

/// The plan of a family roll: some of the family's sections, at least one.
///
/// `outside` compounding sections already sit in the preset beyond the family, and
/// count against the cap; the roll takes at least one section whatever they are.
fn family_plan(draw: &mut Draw, family: Family, outside: usize) -> Plan {
    let severity = draw.severity();
    let available = family.sections();
    let count = draw
        .count(tuning::FAMILY_SECTIONS)
        .clamp(1, available.len());
    let cap = tuning::compound_cap(severity)
        .saturating_sub(outside)
        .max(1);
    let mut weights: Vec<f64> = available
        .iter()
        .map(|&section| lerp(tuning::section_weight(section), severity))
        .collect();
    let mut plan = Plan::new();
    while plan.len() < count {
        let Some(index) = draw.weighted_index(&weights) else {
            break;
        };
        weights[index] = 0.0;
        let section = available[index];
        if !add(&mut plan, section, &[], cap) && plan.is_empty() {
            plan.push((section, Vec::new()));
        }
    }
    plan
}
