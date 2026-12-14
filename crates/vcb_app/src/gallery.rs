//! The preset gallery: every preset for the camera, rendered on the loaded image.
//!
//! An overlay over the central area, opened with G or the Gallery button beside the
//! preset picker. It shows a grid of the presets in the preset folder that name the
//! current camera, each as a thumbnail of the scene in front of the lens rendered
//! through it, with its name and description under it; a preset file that cannot be
//! read, or a preset that cannot be rendered, shows its error in its tile. A filter
//! box narrows the grid to the presets whose name, description or bend sections
//! contain every word typed. The arrow keys move the selection, Enter or a click
//! applies the preset through the preset picker's path and closes the gallery, and
//! Escape or G closes it.
//!
//! The gallery has a second mode, the lab: a batch of [`BATCH`] rolled candidates, new
//! cameras at the Randomize bar's band, of every family or of one, each a preset that
//! exists only in memory, shown as a preset's tile is. The lab's own row picks the
//! band and the family and rolls a new batch (R). On a tile, a click or Enter applies
//! the candidate through the roll path of [`crate::roll`], as a roll, so Back returns
//! to the preset before; Keep (K) saves it to the preset folder under its rolled name,
//! never over another file, after which its tile is marked and the preset shows among
//! the presets; Discard (Delete) takes its tile away. Keep all and Discard the rest act
//! on the whole batch. The batch stays when the gallery closes and opens again, so a
//! look at a candidate in the editor keeps the others; L switches between the presets
//! and the lab, and the gallery opens in the mode it closed in. The lab is a mode of
//! the overlay rather than a section of the presets' grid: each grid fills the area on
//! its own, the arrows stay within one, and the shipped presets' view is as it was.
//!
//! [`Gallery`] holds the tiles, the filter, the lab's batch and the thumbnails, cached
//! per preset file or candidate ([`Subject`]), camera and scene generation, its count
//! of scene changes: a new scene drops the old scene's thumbnails, a preset file that
//! changed or left the folder drops its own, and a candidate's goes with its tile.
//! While the gallery is open the app asks it for the next thumbnails of the mode shown,
//! in grid order and a few at a time, and the render worker renders them behind every
//! preview and full render (see [`crate::render`]).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use eframe::egui::text::LayoutJob;
use eframe::egui::{
    self, Align, Align2, Button, Color32, ComboBox, CornerRadius, Event, FontId, Galley, Key,
    Layout, Margin, Painter, Pos2, Rect, Response, RichText, ScrollArea, Sense, Stroke, StrokeKind,
    TextEdit, TextStyle, Ui, UiBuilder,
};
use vcb_core::random::{Band, Family};
use vcb_core::{Camera, Preset, Scene};

use crate::presets::{self, Entry};
use crate::render::{GALLERY_LONG_EDGE, Subject, Thumbnail, ThumbnailReply};
use crate::roll::{self, Request, Step, band_title, family_title};
use crate::theme;
use crate::viewport::{self, Texture};

/// Height of a tile's image in points.
///
/// A 4:3 thumbnail fills it 256 points wide, so three landscape tiles, or four
/// portrait ones, fit across the central area of the window at its opening size.
const IMAGE_HEIGHT: f32 = theme::GRID * 24.0;

/// Narrowest tile in points, so the longest shipped preset name fits on its line.
const MIN_TILE_WIDTH: f32 = theme::GRID * 25.0;

/// Space between tiles and around a tile's contents, in points.
const GAP: f32 = theme::GRID * 2.0;

/// Rows of description text a tile shows; a longer description ends in an ellipsis.
///
/// Most descriptions of up to 200 characters fit at a tile's width; the tooltip
/// holds the whole text.
const DESCRIPTION_ROWS: usize = 4;

/// Rows of an error message a tile's image box shows, as many as fit in it.
const ERROR_ROWS: usize = 12;

/// Thumbnails asked of the render worker at a time.
///
/// One rendering and one waiting, so the worker never idles between thumbnails, while
/// closing the gallery or narrowing the filter wastes at most two renders.
const IN_FLIGHT: usize = 2;

/// Candidates in a batch of the lab before its grid has been laid out.
///
/// Two rows of three landscape tiles fill the central area of the window at its
/// opening size, under the lab's row of controls, without scrolling. Once the grid has
/// been drawn a batch is as many tiles as it shows without scrolling
/// ([`Gallery::batch_size`]): six landscape tiles or eight portrait ones, as of the
/// sample photo, at the opening size.
pub const BATCH: usize = 6;

/// Fewest candidates in a batch, however small the window: two rows of two.
pub const MIN_BATCH: usize = 4;

/// Most candidates in a batch, however large the window, so a batch fills in within seconds.
pub const MAX_BATCH: usize = 16;

/// Which grid the gallery shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Mode {
    /// The presets of the preset folder.
    #[default]
    Presets,
    /// The lab's batch of rolled candidates.
    Lab,
}

/// What a person does in the lab, by its controls, its keys or a script.
///
/// A candidate is named by its place in the lab's grid as shown, from 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LabAct {
    /// Open the gallery on the lab.
    Open,
    /// Roll a new batch at the band set, of every family (`None`) or of one; with a
    /// seed, the first candidate's, else a fresh one.
    Roll {
        /// The family the candidates' cameras are made of; `None` for every family.
        family: Option<Family>,
        /// The first candidate's seed; each further candidate takes the next.
        seed: Option<u64>,
    },
    /// Apply the candidate at this place and close the gallery.
    Apply(usize),
    /// Save the candidate at this place to the preset folder.
    Keep(usize),
    /// Take the candidate at this place out of the batch.
    Discard(usize),
    /// Save every candidate shown that is not kept yet.
    KeepAll,
    /// Take every candidate shown that is not kept out of the batch.
    DiscardRest,
}

/// What the user did in the gallery during one pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pick {
    /// Nothing that closes the gallery.
    Stay,
    /// Close the gallery.
    Close,
    /// Apply this preset and close the gallery.
    Apply(Entry),
    /// Something in the lab for the app to carry out.
    Lab(LabAct),
}

/// A candidate of the lab: a rolled preset that exists only in memory until kept.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    /// The candidate's number in the session; its thumbnail is cached under it.
    pub id: u64,
    /// The roll that made it.
    pub request: Request,
    /// The preset under edit when the batch was rolled, which the roll started from.
    pub from: Step,
    /// The rolled preset.
    pub preset: Preset,
    /// Its name, the file stem it is kept under: `a520-dusty-box-41`.
    pub name: String,
    /// The file it was kept in, once kept.
    pub kept: Option<PathBuf>,
    /// The lower-case text the filter searches: name, description and bend sections.
    search: String,
}

impl Candidate {
    /// Rolls the candidate `id` as `request` asks from `from`, for `camera`.
    fn roll(id: u64, request: Request, from: Step, camera: &Camera) -> Self {
        let preset = roll::roll(&from.preset, camera, &request);
        let name = roll::stem(&preset, request.seed);
        let search = searchable(&name, &preset);
        Self {
            id,
            request,
            from,
            preset,
            name,
            kept: None,
            search,
        }
    }

    /// The preset's description, which starts with the camera's rolled name.
    #[must_use]
    pub fn description(&self) -> Option<&str> {
        self.preset.description.as_deref()
    }
}

/// The lab: the batch of candidates, the one selected and the family it rolls.
#[derive(Debug, Default)]
struct Lab {
    candidates: Vec<Candidate>,
    /// The id of the selected candidate.
    selected: Option<u64>,
    /// The family of the next batch; `None` for every family.
    family: Option<Family>,
    /// Candidates rolled in the session; the last one's id.
    rolled: u64,
}

/// A thumbnail in the cache.
#[derive(Debug)]
enum Thumb {
    /// The render, and how long it took.
    Ready(Texture, Duration),
    /// Why the preset could not be rendered.
    Failed(String),
}

/// What a thumbnail is cached for: a preset file or a candidate, a camera and a scene.
#[derive(Debug, Clone, PartialEq, Eq)]
struct CacheKey {
    subject: Subject,
    camera: String,
    scene: u64,
}

/// One preset file of the gallery.
#[derive(Debug, Clone)]
struct Tile {
    entry: Entry,
    /// The preset, or why the file cannot be read.
    preset: Result<Preset, String>,
    /// The lower-case text the filter searches: name, description and bend sections.
    search: String,
}

impl Tile {
    /// Reads the preset file of `entry`.
    fn read(entry: &Entry) -> Self {
        let preset = presets::load_preset(&entry.path).map_err(|error| format!("{error:#}"));
        let search = match &preset {
            Ok(preset) => searchable(&entry.name, preset),
            Err(_) => entry.name.to_lowercase(),
        };
        Self {
            entry: entry.clone(),
            preset,
            search,
        }
    }

    /// Whether the tile belongs in the gallery of `camera`; an unreadable file always does.
    fn is_for(&self, camera: &str) -> bool {
        match &self.preset {
            Ok(preset) => preset.camera == camera,
            Err(_) => true,
        }
    }

    /// Whether the tile's text holds every word of `words`.
    fn matches(&self, words: &[String]) -> bool {
        words.iter().all(|word| self.search.contains(word.as_str()))
    }

    /// The cache key of the tile's thumbnail on scene `scene`, if the preset was read.
    fn key(&self, scene: u64) -> Option<CacheKey> {
        let preset = self.preset.as_ref().ok()?;
        Some(CacheKey {
            subject: Subject::File(self.entry.path.clone()),
            camera: preset.camera.clone(),
            scene,
        })
    }
}

/// The lower-case text the filter searches for a preset called `name`.
fn searchable(name: &str, preset: &Preset) -> String {
    let mut search = name.to_lowercase();
    if let Some(description) = &preset.description {
        search.push('\n');
        search.push_str(&description.to_lowercase());
    }
    for section in preset.bend.sections() {
        search.push('\n');
        search.push_str(section);
    }
    search
}

/// The gallery's state: the tiles, the filter, the selection, the lab and the thumbnails.
#[derive(Debug, Default)]
pub struct Gallery {
    open: bool,
    mode: Mode,
    lab: Lab,
    filter: String,
    /// The selected tile, as an index into `tiles`.
    selected: Option<usize>,
    tiles: Vec<Tile>,
    /// The camera whose presets are shown.
    camera: String,
    /// Count of scene changes; thumbnails of earlier scenes are dropped.
    scene: u64,
    thumbnails: Vec<(CacheKey, Thumb)>,
    /// Thumbnails asked for and not yet answered, with the ticket of each request.
    in_flight: Vec<(CacheKey, u64)>,
    /// Thumbnails asked for since the app started; the last one is the newest ticket.
    requests: u64,
    /// Tiles per row in the last layout, for the up and down keys.
    columns: usize,
    /// Tiles the lab's grid showed without scrolling in its last layout.
    capacity: Option<usize>,
    /// Whether to scroll the selected tile into view in the next pass.
    reveal: bool,
}

impl Gallery {
    /// Whether the gallery is open.
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Opens the gallery on the presets of `list` for `camera`, selecting `current`.
    ///
    /// The files are read again, so thumbnails of presets that changed are dropped;
    /// the filter starts empty. The gallery shows the mode it was closed in, and the
    /// lab its batch as it was.
    pub fn open(&mut self, list: &[Entry], camera: &str, current: &str) {
        self.refresh(list);
        camera.clone_into(&mut self.camera);
        self.filter.clear();
        self.selected = self
            .tiles
            .iter()
            .position(|tile| tile.entry.name == current && tile.is_for(camera));
        self.ensure_selection();
        self.open = true;
        self.reveal = true;
    }

    /// Closes the gallery and gives up the keyboard; the thumbnails stay cached.
    ///
    /// No new thumbnail is asked for while it is closed; those already asked for are
    /// still taken in.
    pub fn close(&mut self, ctx: &egui::Context) {
        self.open = false;
        ctx.memory_mut(|memory| memory.surrender_focus(filter_id()));
    }

    /// Takes in a new preset list, dropping the thumbnails of files that changed or left.
    pub fn refresh(&mut self, list: &[Entry]) {
        let tiles: Vec<Tile> = list.iter().map(Tile::read).collect();
        let old = &self.tiles;
        let unchanged = |path: &Path| match (find(old, path), find(&tiles, path)) {
            (Some(before), Some(after)) => {
                before.entry == after.entry && before.preset == after.preset
            }
            _ => false,
        };
        let keep = |key: &CacheKey| match &key.subject {
            Subject::File(path) => unchanged(path),
            Subject::Candidate(_) => true,
        };
        self.thumbnails.retain(|(key, _)| keep(key));
        self.in_flight.retain(|(key, _)| keep(key));
        let selected = self
            .selected
            .and_then(|index| self.tiles.get(index))
            .map(|tile| tile.entry.path.clone());
        self.tiles = tiles;
        self.selected =
            selected.and_then(|path| self.tiles.iter().position(|tile| tile.entry.path == path));
        self.ensure_selection();
    }

    /// Shows the presets of `camera` from now on.
    pub fn set_camera(&mut self, camera: &str) {
        if self.camera != camera {
            camera.clone_into(&mut self.camera);
            self.ensure_selection();
        }
    }

    /// Records that the scene in front of the lens changed; its thumbnails are dropped.
    pub fn scene_changed(&mut self) {
        self.scene += 1;
        let scene = self.scene;
        self.thumbnails.retain(|(key, _)| key.scene == scene);
        self.in_flight.retain(|(key, _)| key.scene == scene);
    }

    /// The scene generation the thumbnails are rendered for.
    #[must_use]
    pub fn scene_generation(&self) -> u64 {
        self.scene
    }

    /// Which grid the gallery shows: the presets or the lab.
    #[must_use]
    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// Shows the grid of `mode` from now on.
    pub fn set_mode(&mut self, mode: Mode) {
        self.mode = mode;
        self.ensure_selection();
        self.reveal = true;
    }

    /// The presets of the presets grid, in grid order: those for the camera that the filter matches.
    #[must_use]
    pub fn shown(&self) -> Vec<&Entry> {
        self.shown_tiles()
            .into_iter()
            .map(|index| &self.tiles[index].entry)
            .collect()
    }

    /// The selected preset, if any is shown.
    #[must_use]
    pub fn selected(&self) -> Option<&Entry> {
        self.selected.map(|index| &self.tiles[index].entry)
    }

    /// Every candidate of the lab's batch, in the order rolled.
    #[must_use]
    pub fn candidates(&self) -> &[Candidate] {
        &self.lab.candidates
    }

    /// The candidates of the lab's grid, in grid order: those for the camera that the filter matches.
    #[must_use]
    pub fn shown_candidates(&self) -> Vec<&Candidate> {
        self.shown_lab()
            .into_iter()
            .map(|index| &self.lab.candidates[index])
            .collect()
    }

    /// The selected candidate of the lab, if any is shown.
    #[must_use]
    pub fn selected_candidate(&self) -> Option<&Candidate> {
        let id = self.lab.selected?;
        self.lab
            .candidates
            .iter()
            .find(|candidate| candidate.id == id)
    }

    /// The family the lab's next batch is made of; `None` for every family.
    #[must_use]
    pub fn family(&self) -> Option<Family> {
        self.lab.family
    }

    /// Makes the lab's next batches of `family`; `None` for every family.
    pub fn set_family(&mut self, family: Option<Family>) {
        self.lab.family = family;
    }

    /// How many candidates a batch of the lab holds: as many as its grid shows without scrolling.
    ///
    /// [`BATCH`] until the lab's grid has been drawn; never fewer than [`MIN_BATCH`]
    /// or more than [`MAX_BATCH`].
    #[must_use]
    pub fn batch_size(&self) -> usize {
        self.capacity.unwrap_or(BATCH).clamp(MIN_BATCH, MAX_BATCH)
    }

    /// Replaces the lab's batch with [`Gallery::batch_size`] candidates rolled from `from` for `camera`.
    ///
    /// The first candidate is rolled as `first` asks, each further one with the next
    /// seed, as `vcb roll --count` takes them. The old batch's thumbnails are dropped
    /// and the first candidate is selected.
    pub fn roll(&mut self, from: &Step, camera: &Camera, first: Request) {
        let candidates: Vec<Candidate> = (0..self.batch_size() as u64)
            .map(|offset| {
                self.lab.rolled += 1;
                let request = first.with_seed(first.seed.wrapping_add(offset));
                Candidate::roll(self.lab.rolled, request, from.clone(), camera)
            })
            .collect();
        self.lab.selected = candidates.first().map(|candidate| candidate.id);
        self.lab.candidates = candidates;
        self.forget_candidates();
        self.reveal = true;
    }

    /// Saves the candidate `id` to the folder `dir` under its rolled name; returns the file.
    ///
    /// A file of that name holding another preset is never overwritten: the name takes
    /// the next free suffix ([`presets::keep`]). Keeping a kept candidate again returns
    /// its file.
    ///
    /// # Errors
    ///
    /// Fails if the lab has no candidate `id` or the file cannot be written.
    pub fn keep(&mut self, id: u64, dir: &Path) -> Result<PathBuf> {
        let candidate = self
            .lab
            .candidates
            .iter_mut()
            .find(|candidate| candidate.id == id)
            .ok_or_else(|| anyhow::anyhow!("the lab has no candidate {id}"))?;
        if let Some(path) = candidate.kept.as_ref().filter(|path| path.exists()) {
            return Ok(path.clone());
        }
        let path = presets::keep(dir, &candidate.name, &candidate.preset)?;
        candidate.kept = Some(path.clone());
        Ok(path)
    }

    /// Takes the candidate `id` out of the lab's batch with its thumbnail; returns whether it was there.
    ///
    /// The selection moves to the next candidate shown, or the one before the last.
    pub fn discard(&mut self, id: u64) -> bool {
        let shown: Vec<u64> = self
            .shown_candidates()
            .iter()
            .map(|candidate| candidate.id)
            .collect();
        let Some(index) = self.lab.candidates.iter().position(|c| c.id == id) else {
            return false;
        };
        self.lab.candidates.remove(index);
        if self.lab.selected == Some(id) {
            let at = shown.iter().position(|&shown| shown == id).unwrap_or(0);
            let rest: Vec<u64> = shown.into_iter().filter(|&shown| shown != id).collect();
            self.lab.selected = rest.get(at.min(rest.len().saturating_sub(1))).copied();
        }
        self.forget_candidates();
        true
    }

    /// Whether the tile of the candidate `id` is complete for the current scene.
    #[must_use]
    pub fn is_candidate_ready(&self, id: u64) -> bool {
        self.lab
            .candidates
            .iter()
            .find(|candidate| candidate.id == id)
            .is_some_and(|candidate| {
                self.thumbnail(&candidate_key(candidate, self.scene))
                    .is_some()
            })
    }

    /// Whether the tile of `entry` is complete for the current scene.
    ///
    /// A tile is complete once its thumbnail, or the error of its render, has come
    /// back; the tile of a file that cannot be read is complete with its error.
    #[must_use]
    pub fn is_ready(&self, entry: &Entry) -> bool {
        self.tiles
            .iter()
            .find(|tile| tile.entry == *entry)
            .is_some_and(|tile| {
                tile.key(self.scene)
                    .is_none_or(|key| self.thumbnail(&key).is_some())
            })
    }

    /// How many thumbnails have been asked of the renderer since the app started.
    #[must_use]
    pub fn requests(&self) -> u64 {
        self.requests
    }

    /// Whether thumbnails are being rendered.
    #[must_use]
    pub fn is_busy(&self) -> bool {
        !self.in_flight.is_empty()
    }

    /// The next thumbnail to render on `scene` through `camera`, in grid order.
    ///
    /// Returns `None` while the gallery is closed, while enough thumbnails are being
    /// rendered, or when every shown tile has one or cannot have one.
    pub fn next_request(&mut self, camera: &Arc<Camera>, scene: &Arc<Scene>) -> Option<Thumbnail> {
        if !self.open || self.in_flight.len() >= IN_FLIGHT {
            return None;
        }
        let wanted = |key: &CacheKey| {
            self.thumbnail(key).is_none() && !self.in_flight.iter().any(|(flying, _)| flying == key)
        };
        let (key, name, preset) = match self.mode {
            Mode::Presets => self.shown_tiles().into_iter().find_map(|index| {
                let tile = &self.tiles[index];
                let key = tile.key(self.scene)?;
                let preset = tile.preset.as_ref().ok()?;
                wanted(&key).then(|| (key, tile.entry.name.clone(), preset.clone()))
            })?,
            Mode::Lab => self.shown_lab().into_iter().find_map(|index| {
                let candidate = &self.lab.candidates[index];
                let key = candidate_key(candidate, self.scene);
                wanted(&key).then(|| (key, candidate.name.clone(), candidate.preset.clone()))
            })?,
        };
        let subject = key.subject.clone();
        self.requests += 1;
        self.in_flight.push((key, self.requests));
        Some(Thumbnail {
            ticket: self.requests,
            subject,
            name,
            preset,
            camera: Arc::clone(camera),
            scene: Arc::clone(scene),
            scene_generation: self.scene,
        })
    }

    /// Takes in a thumbnail from the renderer; returns whether it was still wanted.
    ///
    /// A thumbnail of an earlier scene, or of a preset file that has changed since it
    /// was asked for, is dropped.
    pub fn receive(&mut self, ctx: &egui::Context, reply: ThumbnailReply) -> bool {
        let key = CacheKey {
            subject: reply.subject,
            camera: reply.camera,
            scene: reply.scene_generation,
        };
        let Some(position) = self
            .in_flight
            .iter()
            .position(|(flying, ticket)| *flying == key && *ticket == reply.ticket)
        else {
            return false;
        };
        self.in_flight.remove(position);
        let thumb = match reply.outcome {
            Ok(output) => Thumb::Ready(
                Texture::upload(ctx, "thumbnail", output.image),
                output.elapsed,
            ),
            Err(message) => Thumb::Failed(message),
        };
        self.thumbnails.push((key, thumb));
        true
    }

    /// Takes the gallery's keys from this pass's input: arrows, Enter and Escape, and the lab's.
    ///
    /// Acts only while no control has the keyboard, or the filter box has it; then
    /// the up and down arrows, Enter and Escape still reach the gallery, and the left
    /// and right arrows move the filter's cursor. While no control has the keyboard, L
    /// switches between the presets and the lab, and in the lab R rolls a new batch, K
    /// keeps the selected candidate and Delete or Backspace discards it.
    pub fn keys(&mut self, ctx: &egui::Context) -> Pick {
        if !self.open {
            return Pick::Stay;
        }
        let in_filter = ctx.memory(|memory| memory.has_focus(filter_id()));
        let free =
            !ctx.egui_wants_keyboard_input() && ctx.memory(|memory| memory.focused().is_none());
        if !(in_filter || free) {
            return Pick::Stay;
        }
        let lab = self.mode == Mode::Lab;
        let columns = self.columns.max(1).cast_signed();
        let mut moves = Vec::new();
        let mut pick = Pick::Stay;
        let mut apply = false;
        let mut switch = false;
        let mut act = None;
        ctx.input_mut(|input| {
            input.events.retain(|event| {
                let Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } = event
                else {
                    return true;
                };
                if modifiers.command || modifiers.ctrl || modifiers.alt || modifiers.mac_cmd {
                    return true;
                }
                match key {
                    Key::Escape => pick = Pick::Close,
                    Key::Enter => apply = true,
                    Key::ArrowUp => moves.push(-columns),
                    Key::ArrowDown => moves.push(columns),
                    Key::ArrowLeft if free => moves.push(-1),
                    Key::ArrowRight if free => moves.push(1),
                    Key::L if free => switch = true,
                    Key::R if free && lab => act = Some(Key::R),
                    Key::K if free && lab => act = Some(Key::K),
                    Key::Delete | Key::Backspace if free && lab => act = Some(Key::Delete),
                    _ => return true,
                }
                false
            });
        });
        for delta in moves {
            self.step(delta);
        }
        if pick == Pick::Close {
            return pick;
        }
        if switch {
            let mode = if lab { Mode::Presets } else { Mode::Lab };
            self.set_mode(mode);
            return Pick::Stay;
        }
        if lab {
            let place = self.selected_place();
            return match (act, place) {
                (Some(Key::R), _) => Pick::Lab(LabAct::Roll {
                    family: self.lab.family,
                    seed: None,
                }),
                (Some(Key::K), Some(place)) => Pick::Lab(LabAct::Keep(place)),
                (Some(Key::Delete), Some(place)) => Pick::Lab(LabAct::Discard(place)),
                (None, Some(place)) if apply => Pick::Lab(LabAct::Apply(place)),
                _ => Pick::Stay,
            };
        }
        match self.selected() {
            Some(entry) if apply => Pick::Apply(entry.clone()),
            _ => Pick::Stay,
        }
    }

    /// Draws the gallery over `ui`'s whole area.
    ///
    /// `aspect` is the width over the height of the full render on screen, which the
    /// tiles' images take; `None` says that no image is loaded. The lab's band buttons
    /// set `band`, the Randomize bar's; `hands` says that a new camera takes the
    /// bender's hands, as while a video is loaded.
    pub fn show(&mut self, ui: &mut Ui, aspect: Option<f32>, band: &mut Band, hands: bool) -> Pick {
        let rect = ui.available_rect_before_wrap();
        ui.painter()
            .rect_filled(rect, CornerRadius::ZERO, theme::CANVAS);
        let mut pick = Pick::Stay;
        egui::Frame::new()
            .inner_margin(Margin::same(GAP as i8))
            .show(ui, |ui| {
                ui.set_min_size(rect.size() - egui::vec2(GAP, GAP) * 2.0);
                if self.header(ui) {
                    pick = Pick::Close;
                }
                if self.mode == Mode::Lab
                    && let Some(act) = self.lab_bar(ui, band, hands)
                {
                    pick = Pick::Lab(act);
                }
                self.hint(ui, aspect.is_some(), *band, hands);
                ui.add_space(theme::GRID);
                let chosen = match self.mode {
                    Mode::Presets => self.grid(ui, aspect).map(Pick::Apply),
                    Mode::Lab => self.lab_grid(ui, aspect).map(Pick::Lab),
                };
                if let Some(chosen) = chosen {
                    pick = chosen;
                }
            });
        pick
    }

    /// The title, the mode tabs, the filter box, the count and the close button; returns whether to close.
    ///
    /// Close keeps its place on the right; the rest wraps onto a second line in a
    /// narrow window rather than running under the inspector.
    fn header(&mut self, ui: &mut Ui) -> bool {
        let mut close = false;
        let height = ui.spacing().interact_size.y;
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), height),
            Layout::right_to_left(Align::Min),
            |ui| {
                close = ui
                    .button("Close")
                    .on_hover_text("Close the gallery (Esc or G)")
                    .clicked();
                ui.with_layout(
                    Layout::left_to_right(Align::Center).with_main_wrap(true),
                    |ui| self.header_items(ui),
                );
            },
        );
        close
    }

    /// The header's title, mode tabs, filter box and count, left to right.
    fn header_items(&mut self, ui: &mut Ui) {
        {
            ui.label(RichText::new("Gallery").heading().color(theme::TEXT));
            ui.add_space(theme::GRID);
            for (mode, label, hover) in [
                (
                    Mode::Presets,
                    "Presets",
                    "Every preset in the preset folder for the camera (L switches)",
                ),
                (
                    Mode::Lab,
                    "Lab",
                    "A batch of rolled cameras to pick from by eye, keep or discard (L switches)",
                ),
            ] {
                if ui
                    .selectable_label(self.mode == mode, label)
                    .on_hover_text(hover)
                    .clicked()
                    && self.mode != mode
                {
                    self.set_mode(mode);
                }
            }
            ui.add_space(theme::GRID);
            let filter = ui.add(
                TextEdit::singleline(&mut self.filter)
                    .id(filter_id())
                    .hint_text("Filter by name, description or bend")
                    .desired_width(theme::GRID * 32.0),
            );
            if filter.changed() {
                self.ensure_selection();
                self.reveal = true;
            }
            ui.label(RichText::new(self.count()).color(theme::TEXT_WEAK));
        }
    }

    /// What the count beside the filter says for the mode shown.
    fn count(&self) -> String {
        match self.mode {
            Mode::Presets => {
                let total = self
                    .tiles
                    .iter()
                    .filter(|tile| tile.is_for(&self.camera))
                    .count();
                format!(
                    "{} of {total} presets for the {}",
                    self.shown_tiles().len(),
                    self.camera
                )
            }
            Mode::Lab => {
                let total = self
                    .lab
                    .candidates
                    .iter()
                    .filter(|candidate| candidate.preset.camera == self.camera)
                    .count();
                let kept = self
                    .lab
                    .candidates
                    .iter()
                    .filter(|candidate| candidate.kept.is_some())
                    .count();
                format!(
                    "{} of {total} candidates, {kept} kept",
                    self.shown_lab().len()
                )
            }
        }
    }

    /// The lab's row: the band, the family, Roll, Keep all and Discard the rest.
    fn lab_bar(&mut self, ui: &mut Ui, band: &mut Band, hands: bool) -> Option<LabAct> {
        let mut act = None;
        ui.add_space(theme::GRID * 0.5);
        ui.horizontal_wrapped(|ui| {
            for choice in Band::ALL {
                let title = band_title(choice);
                if ui
                    .selectable_label(*band == choice, title)
                    .on_hover_text(format!(
                        "Roll the batch at the {choice} severity, the Randomize bar's band"
                    ))
                    .clicked()
                {
                    *band = choice;
                }
            }
            ui.separator();
            let shown = self.lab.family.map_or("Every family", family_title);
            ComboBox::from_id_salt("lab-family")
                .selected_text(shown)
                .width(theme::GRID * 16.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.lab.family, None, "Every family")
                        .on_hover_text("A whole new camera: a story of what the bender did");
                    for family in Family::ALL {
                        ui.selectable_value(&mut self.lab.family, Some(family), family_title(family))
                            .on_hover_text(format!(
                                "A new camera with the {} family's sections alone",
                                family.name()
                            ));
                    }
                })
                .response
                .on_hover_text("What the candidates' cameras are made of: every family, as New camera rolls, or one");
            let what = self
                .lab
                .family
                .map_or_else(|| "new cameras".to_owned(), |family| format!("new cameras of the {} family", family.name()));
            let hands = if hands {
                ", each with the bender's hands for the video"
            } else {
                ""
            };
            if ui
                .button("Roll")
                .on_hover_text(format!(
                    "Roll a new batch: {} {what} at the {band} severity{hands}, from the session's readout and scene (R)",
                    self.batch_size()
                ))
                .clicked()
            {
                act = Some(LabAct::Roll {
                    family: self.lab.family,
                    seed: None,
                });
            }
            ui.separator();
            let unkept = self
                .shown_candidates()
                .iter()
                .any(|candidate| candidate.kept.is_none());
            if ui
                .add_enabled(unkept, Button::new("Keep all"))
                .on_hover_text("Save every candidate shown to the preset folder under its rolled name")
                .clicked()
            {
                act = Some(LabAct::KeepAll);
            }
            if ui
                .add_enabled(unkept, Button::new("Discard the rest"))
                .on_hover_text("Take every candidate shown that is not kept out of the batch")
                .clicked()
            {
                act = Some(LabAct::DiscardRest);
            }
        });
        act
    }

    /// The line under the header that says what the tiles are and what the keys do.
    fn hint(&self, ui: &mut Ui, scene: bool, band: Band, hands: bool) {
        let hint = match (self.mode, scene) {
            (_, false) => match self.mode {
                Mode::Presets => "Open a photo or a video to see every preset on it.".to_owned(),
                Mode::Lab => "Open a photo or a video to see the candidates on it.".to_owned(),
            },
            (Mode::Presets, true) => format!(
                "Each tile is the first frame from power-on, {GALLERY_LONG_EDGE} pixels on \
                 the long edge. Click or Enter applies the preset; the arrows move."
            ),
            (Mode::Lab, true) if self.lab.candidates.is_empty() => format!(
                "Roll a batch of {} new cameras at the {band} severity to pick from by eye (R).",
                self.batch_size()
            ),
            (Mode::Lab, true) => {
                let hands = if hands {
                    " with the bender's hands"
                } else {
                    ""
                };
                format!(
                    "Rolled cameras{hands}, each the first frame from power-on. Click or Enter \
                     applies one (Back returns), K keeps it as a preset file, Delete discards it, \
                     R rolls anew."
                )
            }
        };
        ui.label(RichText::new(hint).color(theme::TEXT_WEAK));
    }

    /// Columns and the tile width for `available` points across, for images of `aspect`.
    fn layout(available: f32, aspect: Option<f32>) -> (usize, f32) {
        let image_width = IMAGE_HEIGHT * aspect.unwrap_or(4.0 / 3.0).clamp(0.5, 2.0);
        let narrowest = (image_width + GAP).max(MIN_TILE_WIDTH);
        let columns = ((available + GAP) / (narrowest + GAP)).floor().max(1.0) as usize;
        let width = (available - GAP * (columns - 1) as f32) / columns as f32;
        (columns, width)
    }

    /// The grid of tiles in a scroll area; returns the preset clicked, if any.
    ///
    /// Each row holds as many tiles as fit at their narrowest, widened to fill it.
    fn grid(&mut self, ui: &mut Ui, aspect: Option<f32>) -> Option<Entry> {
        let shown = self.shown_tiles();
        if shown.is_empty() {
            ui.label(RichText::new("No preset matches the filter.").color(theme::TEXT_WEAK));
            return None;
        }
        let scene = aspect.is_some();
        let mut clicked = None;
        let reveal = std::mem::take(&mut self.reveal);
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let (columns, width) = Self::layout(ui.available_width(), aspect);
                self.columns = columns;
                ui.spacing_mut().item_spacing = egui::vec2(GAP, GAP);
                for row in shown.chunks(columns) {
                    ui.horizontal(|ui| {
                        for &index in row {
                            let selected = self.selected == Some(index);
                            let response = self.tile(ui, index, width, selected, scene);
                            if selected && reveal {
                                response.scroll_to_me(None);
                            }
                            if response.clicked() {
                                self.selected = Some(index);
                                clicked = Some(self.tiles[index].entry.clone());
                            }
                        }
                    });
                }
            });
        clicked
    }

    /// The lab's grid of candidates in a scroll area; returns what a click on a tile asked.
    fn lab_grid(&mut self, ui: &mut Ui, aspect: Option<f32>) -> Option<LabAct> {
        let (columns, _) = Self::layout(ui.available_width(), aspect);
        let rows = ((ui.available_height() + GAP) / (tile_height(ui) + GAP))
            .floor()
            .max(1.0) as usize;
        self.capacity = Some(columns * rows);
        let shown = self.shown_lab();
        if shown.is_empty() {
            if !self.lab.candidates.is_empty() {
                ui.label(RichText::new("No candidate matches the filter.").color(theme::TEXT_WEAK));
            }
            return None;
        }
        let scene = aspect.is_some();
        let mut asked = None;
        let reveal = std::mem::take(&mut self.reveal);
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let (columns, width) = Self::layout(ui.available_width(), aspect);
                self.columns = columns;
                ui.spacing_mut().item_spacing = egui::vec2(GAP, GAP);
                for (row_number, row) in shown.chunks(columns).enumerate() {
                    ui.horizontal(|ui| {
                        for (column, &index) in row.iter().enumerate() {
                            let place = row_number * columns + column;
                            let id = self.lab.candidates[index].id;
                            let selected = self.lab.selected == Some(id);
                            let (response, act) =
                                self.candidate_tile(ui, index, width, selected, scene);
                            if selected && reveal {
                                response.scroll_to_me(None);
                            }
                            match act {
                                Some(TileAct::Keep) => asked = Some(LabAct::Keep(place)),
                                Some(TileAct::Discard) => asked = Some(LabAct::Discard(place)),
                                None if response.clicked() => {
                                    self.lab.selected = Some(id);
                                    asked = Some(LabAct::Apply(place));
                                }
                                None => {}
                            }
                        }
                    });
                }
            });
        asked
    }

    /// Draws one tile `width` points wide: the thumbnail or its placeholder, the name
    /// and the description.
    fn tile(&self, ui: &mut Ui, index: usize, width: f32, selected: bool, scene: bool) -> Response {
        let tile = &self.tiles[index];
        let thumb = tile.key(self.scene).and_then(|key| self.thumbnail(&key));
        let description = tile
            .preset
            .as_ref()
            .ok()
            .and_then(|preset| preset.description.as_deref());
        let face = Face {
            name: &tile.entry.name,
            description,
            preset: &tile.preset,
            thumb,
            selected,
            scene,
            kept: false,
        };
        let response = face.paint(ui, width);
        let rendered = rendered(thumb);
        let hover = match description {
            Some(description) => format!("Apply {}{rendered}\n{description}", tile.entry.name),
            None => format!("Apply {}{rendered}", tile.entry.name),
        };
        response.on_hover_text(hover)
    }

    /// Draws a candidate's tile, as a preset's, with Keep and Discard in its image's top right corner.
    fn candidate_tile(
        &self,
        ui: &mut Ui,
        index: usize,
        width: f32,
        selected: bool,
        scene: bool,
    ) -> (Response, Option<TileAct>) {
        let candidate = &self.lab.candidates[index];
        let thumb = self.thumbnail(&candidate_key(candidate, self.scene));
        let preset = Ok(candidate.preset.clone());
        let face = Face {
            name: &candidate.name,
            description: candidate.description(),
            preset: &preset,
            thumb,
            selected,
            scene,
            kept: candidate.kept.is_some(),
        };
        let response = face.paint(ui, width);
        let image = image_rect(response.rect);
        let corner = Rect::from_min_size(
            image.min,
            egui::vec2(image.width(), ui.spacing().interact_size.y),
        )
        .shrink(theme::GRID * 0.5);
        let mut act = None;
        let mut buttons = ui.new_child(
            UiBuilder::new()
                .max_rect(corner)
                .layout(Layout::right_to_left(Align::Center)),
        );
        buttons.spacing_mut().item_spacing.x = theme::GRID * 0.5;
        if buttons
            .add(Button::new("×").small())
            .on_hover_text("Discard: take the candidate out of the batch (Delete)")
            .clicked()
        {
            act = Some(TileAct::Discard);
        }
        match &candidate.kept {
            Some(path) => {
                buttons
                    .add(
                        Button::new(RichText::new("kept").small().color(theme::ACCENT))
                            .small()
                            .sense(Sense::hover()),
                    )
                    .on_hover_text(format!("Kept as {}", path.display()));
            }
            None => {
                if buttons
                    .add(Button::new("Keep").small())
                    .on_hover_text(format!(
                        "Keep: save the candidate to the preset folder as {}.toml, or the next free name (K)",
                        candidate.name
                    ))
                    .clicked()
                {
                    act = Some(TileAct::Keep);
                }
            }
        }
        let rendered = rendered(thumb);
        let seed = candidate.request.seed;
        let band = candidate.request.band;
        let hover = match candidate.description() {
            Some(description) => format!(
                "Apply {}, rolled {band} with seed {seed}{rendered}\n{description}",
                candidate.name
            ),
            None => format!(
                "Apply {}, rolled {band} with seed {seed}{rendered}",
                candidate.name
            ),
        };
        (response.on_hover_text(hover), act)
    }

    /// The indices of the tiles shown, in grid order.
    fn shown_tiles(&self) -> Vec<usize> {
        let words = self.words();
        self.tiles
            .iter()
            .enumerate()
            .filter(|(_, tile)| tile.is_for(&self.camera) && tile.matches(&words))
            .map(|(index, _)| index)
            .collect()
    }

    /// The indices of the lab's candidates shown, in grid order.
    fn shown_lab(&self) -> Vec<usize> {
        let words = self.words();
        self.lab
            .candidates
            .iter()
            .enumerate()
            .filter(|(_, candidate)| {
                candidate.preset.camera == self.camera
                    && words
                        .iter()
                        .all(|word| candidate.search.contains(word.as_str()))
            })
            .map(|(index, _)| index)
            .collect()
    }

    /// The filter's words, in lower case.
    fn words(&self) -> Vec<String> {
        self.filter
            .split_whitespace()
            .map(str::to_lowercase)
            .collect()
    }

    /// The selected candidate's place in the lab's grid as shown.
    fn selected_place(&self) -> Option<usize> {
        let id = self.lab.selected?;
        self.shown_candidates()
            .iter()
            .position(|candidate| candidate.id == id)
    }

    /// The cached thumbnail for `key`.
    fn thumbnail(&self, key: &CacheKey) -> Option<&Thumb> {
        self.thumbnails
            .iter()
            .find(|(cached, _)| cached == key)
            .map(|(_, thumb)| thumb)
    }

    /// Drops the thumbnails of candidates that left the batch, and the requests for them.
    fn forget_candidates(&mut self) {
        let ids: Vec<u64> = self.lab.candidates.iter().map(|c| c.id).collect();
        let keep = |key: &CacheKey| match key.subject {
            Subject::Candidate(id) => ids.contains(&id),
            Subject::File(_) => true,
        };
        self.thumbnails.retain(|(key, _)| keep(key));
        self.in_flight.retain(|(key, _)| keep(key));
    }

    /// Keeps the selections on shown tiles: the first one if the selected is hidden.
    fn ensure_selection(&mut self) {
        let shown = self.shown_tiles();
        if !self.selected.is_some_and(|index| shown.contains(&index)) {
            self.selected = shown.first().copied();
        }
        let shown: Vec<u64> = self.shown_candidates().iter().map(|c| c.id).collect();
        if !self.lab.selected.is_some_and(|id| shown.contains(&id)) {
            self.lab.selected = shown.first().copied();
        }
    }

    /// Moves the selection of the mode shown `delta` tiles along the grid, stopping at its ends.
    fn step(&mut self, delta: isize) {
        match self.mode {
            Mode::Presets => {
                let shown = self.shown_tiles();
                if let Some(to) = stepped(&shown, self.selected, delta) {
                    self.selected = Some(to);
                }
            }
            Mode::Lab => {
                let shown: Vec<u64> = self.shown_candidates().iter().map(|c| c.id).collect();
                if let Some(to) = stepped(&shown, self.lab.selected, delta) {
                    self.lab.selected = Some(to);
                }
            }
        }
        self.reveal = true;
    }
}

/// What a click on a candidate's own buttons asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TileAct {
    Keep,
    Discard,
}

/// The item `delta` places from `selected` along `shown`, stopping at its ends; `None` if none is shown.
fn stepped<T: Copy + PartialEq>(shown: &[T], selected: Option<T>, delta: isize) -> Option<T> {
    let last = shown.len().checked_sub(1)?;
    let at = selected
        .and_then(|item| shown.iter().position(|&shown| shown == item))
        .unwrap_or(0);
    Some(shown[at.saturating_add_signed(delta).min(last)])
}

/// The image box of the tile whose rectangle is `tile`.
fn image_rect(tile: Rect) -> Rect {
    Rect::from_min_size(
        tile.min + egui::vec2(GAP, GAP) * 0.5,
        egui::vec2(tile.width() - GAP, IMAGE_HEIGHT),
    )
}

/// The height of a tile in points: its image, its name and its description's rows.
fn tile_height(ui: &Ui) -> f32 {
    GAP * 0.5
        + IMAGE_HEIGHT
        + theme::GRID
        + ui.text_style_height(&TextStyle::Body)
        + theme::GRID * 0.5
        + ui.text_style_height(&TextStyle::Small) * DESCRIPTION_ROWS as f32
        + GAP * 0.5
}

/// The cache key of `candidate`'s thumbnail on scene `scene`.
fn candidate_key(candidate: &Candidate, scene: u64) -> CacheKey {
    CacheKey {
        subject: Subject::Candidate(candidate.id),
        camera: candidate.preset.camera.clone(),
        scene,
    }
}

/// What a tile's hover adds about its render: `" (rendered in 31 ms)"` once it came.
fn rendered(thumb: Option<&Thumb>) -> String {
    match thumb {
        Some(Thumb::Ready(_, elapsed)) => {
            format!(" (rendered in {:.0} ms)", elapsed.as_secs_f64() * 1e3)
        }
        _ => String::new(),
    }
}

/// What a tile shows: the thumbnail, the name, the description, and its marks.
struct Face<'a> {
    name: &'a str,
    description: Option<&'a str>,
    preset: &'a Result<Preset, String>,
    thumb: Option<&'a Thumb>,
    selected: bool,
    scene: bool,
    /// Whether the tile is a candidate kept as a preset file, which its name's colour marks.
    kept: bool,
}

impl Face<'_> {
    /// Paints the tile `width` points wide and returns its response to clicks.
    fn paint(&self, ui: &mut Ui, width: f32) -> Response {
        let name_font = TextStyle::Body.resolve(ui.style());
        let small_font = TextStyle::Small.resolve(ui.style());
        let height = tile_height(ui);
        let (rect, response) = ui.allocate_exact_size(egui::vec2(width, height), Sense::click());
        let painter = ui.painter_at(rect);
        let radius = CornerRadius::same(4);
        let fill = if self.selected {
            theme::HOUSING
        } else {
            theme::PANEL
        };
        painter.rect_filled(rect, radius, fill);
        let image = image_rect(rect);
        picture(
            &painter,
            image,
            self.preset,
            self.thumb,
            &small_font,
            self.scene,
        );
        let name_at = egui::pos2(image.left(), image.bottom() + theme::GRID);
        let name_colour = if self.selected || self.kept {
            theme::ACCENT
        } else {
            theme::TEXT
        };
        painter.text(name_at, Align2::LEFT_TOP, self.name, name_font, name_colour);
        if let Some(description) = self.description {
            let galley = wrapped(
                &painter,
                description,
                &small_font,
                theme::TEXT_WEAK,
                image.width(),
                DESCRIPTION_ROWS,
            );
            let at = name_at
                + egui::vec2(
                    0.0,
                    ui.text_style_height(&TextStyle::Body) + theme::GRID * 0.5,
                );
            painter.galley(at, galley, theme::TEXT_WEAK);
        }
        let stroke = if self.selected {
            Stroke::new(2.0, theme::ACCENT)
        } else if self.kept {
            Stroke::new(1.0, theme::ACCENT_FAINT)
        } else if response.hovered() {
            Stroke::new(1.0, theme::LINE)
        } else {
            Stroke::NONE
        };
        painter.rect_stroke(rect, radius, stroke, StrokeKind::Inside);
        response
    }
}

/// Paints a tile's image box: the thumbnail, the error, or a placeholder until it comes.
fn picture(
    painter: &Painter,
    image: Rect,
    preset: &Result<Preset, String>,
    thumb: Option<&Thumb>,
    font: &FontId,
    scene: bool,
) {
    painter.rect_filled(image, CornerRadius::ZERO, theme::SLOT);
    match (preset, thumb) {
        (Err(message), _) | (Ok(_), Some(Thumb::Failed(message))) => {
            let galley = wrapped(
                painter,
                message,
                font,
                theme::ERROR,
                image.width() - GAP,
                ERROR_ROWS,
            );
            painter.galley(image.min + egui::vec2(GAP, GAP) * 0.5, galley, theme::ERROR);
        }
        (Ok(_), Some(Thumb::Ready(texture, _))) => {
            let size = texture.size();
            painter.image(
                texture.id(),
                viewport::contain(image, size.x, size.y),
                Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        (Ok(_), None) => {
            painter.text(
                image.center(),
                Align2::CENTER_CENTER,
                if scene { "rendering…" } else { "no image" },
                font.clone(),
                theme::TEXT_WEAK,
            );
        }
    }
}

/// The tile of the preset file at `path`.
fn find<'a>(tiles: &'a [Tile], path: &Path) -> Option<&'a Tile> {
    tiles.iter().find(|tile| tile.entry.path == path)
}

/// The id of the filter box, which the keys ask about.
fn filter_id() -> egui::Id {
    egui::Id::unique("gallery-filter")
}

/// `text` laid out at `width`, cut to `rows` rows with an ellipsis.
fn wrapped(
    painter: &Painter,
    text: &str,
    font: &FontId,
    colour: Color32,
    width: f32,
    rows: usize,
) -> Arc<Galley> {
    let mut job = LayoutJob::simple(text.to_owned(), font.clone(), colour, width);
    job.wrap.max_rows = rows;
    job.wrap.overflow_character = Some('…');
    painter.layout_job(job)
}
