//! Mistakes in the picture: nothing there, nothing to see, a flash, the same shot twice.

use reframe_core::{
    AssetKind, Clip, ClipKind, Id, Project, TICKS_PER_SECOND, Ticks, Timeline, TrackKind,
};

use super::{Bench, Code, seconds};
use crate::footage::Flaw;

/// A shot that is over this fast is not seen as one.
const FLASH: Ticks = Ticks(TICKS_PER_SECOND / 10);
/// Shorter than this, a flaw does not disturb.
const BLACK: Ticks = Ticks(TICKS_PER_SECOND / 5);
const FLAWED: Ticks = Ticks(TICKS_PER_SECOND);
/// Less than this in common is no repeat that anybody notices.
const REPEATED: Ticks = Ticks(TICKS_PER_SECOND / 2);

pub fn end(clip: &Clip) -> Ticks {
    Ticks(clip.start.0.saturating_add(clip.duration.0))
}

fn has_picture(clip: &Clip) -> bool {
    !matches!(clip.kind, ClipKind::Text(_) | ClipKind::Effect)
}

/// The tracks that are seen, the lowest first.
pub fn visible(project: &Project) -> impl Iterator<Item = &Clip> {
    let tracks = project.timeline.tracks();
    let tracks = tracks.filter(|(track, kind)| *kind != TrackKind::Audio && !track.hidden);
    tracks.flat_map(|(track, _)| &track.clips)
}

/// Whether nothing below this clip is seen.
pub fn covers(clip: &Clip) -> bool {
    let whole = matches!(
        clip.kind,
        ClipKind::Media { .. } | ClipKind::Compound { .. } | ClipKind::Freeze { .. }
    );
    let transform = &clip.transform;
    let large = transform.scale_x >= 0.99 && transform.scale_y >= 0.99;
    let there = transform.position_x.abs() < 1.0 && transform.position_y.abs() < 1.0;
    let solid = clip.opacity > 0.99 && clip.mask.is_none() && clip.chroma_key.is_none();
    whole && large && there && solid && !clip.cutout && clip.keyframes.is_empty()
}

/// The clips above the main track that hide it.
pub fn covering(project: &Project) -> Vec<&Clip> {
    let overlay = project
        .timeline
        .overlay
        .iter()
        .filter(|track| !track.hidden);
    let clips = overlay.flat_map(|track| &track.clips);
    clips.filter(|clip| covers(clip)).collect()
}

/// The parts of `span` that none of `hiding` covers.
fn left_of(span: (Ticks, Ticks), hiding: &[(Ticks, Ticks)]) -> Vec<(Ticks, Ticks)> {
    let mut left = vec![span];
    for (from, to) in hiding {
        let pieces = left.into_iter().flat_map(|(start, end)| {
            let before = (start, end.min(*from));
            let after = (start.max(*to), end);
            // Without anything in common the piece stays whole.
            match *from < end && *to > start {
                true => vec![before, after],
                false => vec![(start, end)],
            }
        });
        left = pieces.filter(|(start, end)| start < end).collect();
    }
    left
}

/// The files whose picture is on the timeline, each once.
pub fn media(project: &Project) -> Vec<Id> {
    let mut found = Vec::new();
    for clip in visible(project).filter(|clip| matches!(clip.kind, ClipKind::Media { .. })) {
        if let Some(id) = clip.asset().filter(|id| !found.contains(id)) {
            found.push(id);
        }
    }
    found
}

pub fn look(bench: &mut Bench) {
    let project = bench.project;
    missing(bench, &project.timeline, None);
    gaps(bench);
    let clips: Vec<&Clip> = visible(project).collect();
    flashes(bench, &clips);
    let films: Vec<(&Clip, Id)> = clips
        .into_iter()
        .filter_map(|c| Some((c, film(bench, c)?)))
        .collect();
    for (clip, media) in &films {
        flaws(bench, clip, *media);
        remnants(bench, clip, *media);
    }
    repeats(bench, &films);
}

/// The video that a clip plays.
fn film(bench: &Bench, clip: &Clip) -> Option<Id> {
    let ClipKind::Media { asset } = clip.kind else {
        return None;
    };
    let info = bench.infos.get(&asset)?;
    (info.kind == AssetKind::Video).then_some(asset)
}

/// `outer` is the clip of the timeline around a clip inside of a compound.
fn missing(bench: &mut Bench, timeline: &Timeline, outer: Option<&Clip>) {
    for clip in timeline.tracks().flat_map(|(track, _)| &track.clips) {
        let place = outer.unwrap_or(clip);
        if let ClipKind::Compound { timeline } = &clip.kind {
            missing(bench, timeline, Some(place));
        }
        let info = clip.asset().and_then(|id| bench.infos.get(&id));
        let Some(info) = info.filter(|info| info.missing || info.error.is_some()) else {
            continue;
        };
        let what = if info.missing {
            "is missing"
        } else {
            "cannot be read"
        };
        let message = format!("{} {what}", info.name);
        bench.add(
            Code::MissingMedia,
            (place.start, end(place)),
            &[place.id],
            message,
        );
    }
}

fn gaps(bench: &mut Bench) {
    let project = bench.project;
    let main = &project.timeline.main;
    if main.hidden || main.clips.is_empty() {
        return;
    }
    let mut pictures: Vec<(Ticks, Ticks)> = main.clips.iter().map(|c| (c.start, end(c))).collect();
    let above = project
        .timeline
        .overlay
        .iter()
        .filter(|track| !track.hidden);
    let above = above.flat_map(|track| &track.clips);
    let above = above.filter(|clip| has_picture(clip));
    pictures.extend(above.map(|clip| (clip.start, end(clip))));
    let frame = project.canvas.frame_rate.ticks_per_frame();
    let duration = project.duration();
    for (from, to) in left_of(bench.whole(), &pictures) {
        if to.0 - from.0 < frame.0 {
            continue;
        }
        let length = seconds(Ticks(to.0 - from.0));
        let message = match to == duration {
            true => format!("the picture ends {length} s before the video does"),
            false => format!("there is no picture for {length} s"),
        };
        bench.add(Code::Gap, (from, to), &[], message);
    }
}

fn flashes(bench: &mut Bench, clips: &[&Clip]) {
    let short = |clip: &Clip| clip.duration < FLASH;
    for clip in clips.iter().filter(|clip| has_picture(clip) && short(clip)) {
        // Several in a row are a style, one alone is a leftover.
        let beside = |other: &&&Clip| {
            other.id != clip.id && (end(other) == clip.start || other.start == end(clip))
        };
        if clips.iter().filter(beside).any(|other| short(other)) {
            continue;
        }
        let message = format!("this clip shows for {} s only", seconds(clip.duration));
        bench.add(
            Code::FlashFrame,
            (clip.start, end(clip)),
            &[clip.id],
            message,
        );
    }
}

/// Where the footage itself changes the shot just behind a cut or just before one.
fn remnants(bench: &mut Bench, clip: &Clip, media: Id) {
    let picture = bench
        .known
        .get(&media)
        .and_then(|known| known.picture.clone());
    let (Some(picture), Ok((from, to))) = (picture, clip.source_range()) else {
        return;
    };
    if clip.duration.0 < 3 * FLASH.0 {
        return;
    }
    for shot in picture.shots.iter().skip(1) {
        if shot.from <= from || shot.from >= to {
            continue;
        }
        let edges = [(from, shot.from), (shot.from, to)];
        for span in edges
            .into_iter()
            .filter_map(|(a, b)| clip.place_source(a, b))
        {
            if span.1.0 - span.0.0 < FLASH.0 {
                let place = if span.0 == clip.start {
                    "begins"
                } else {
                    "ends"
                };
                let length = seconds(Ticks(span.1.0 - span.0.0));
                let message = format!("the clip {place} with {length} s of another shot");
                bench.add(Code::FlashFrame, span, &[clip.id], message);
            }
        }
    }
}

/// Adds a part of the timeline, joined to those it touches.
fn join(spans: &mut Vec<(Ticks, Ticks)>, (mut from, mut to): (Ticks, Ticks)) {
    spans.retain(|(start, end)| {
        let apart = *end < from || *start > to;
        if !apart {
            (from, to) = (from.min(*start), to.max(*end));
        }
        apart
    });
    spans.push((from, to));
}

fn flaws(bench: &mut Bench, clip: &Clip, media: Id) {
    let picture = bench
        .known
        .get(&media)
        .and_then(|known| known.picture.clone());
    let faults = picture
        .as_deref()
        .map_or(&[][..], |picture| &picture.faults);
    let held = bench.infos.get(&media).and_then(|info| info.held_in(clip));
    let above = covering(bench.project)
        .into_iter()
        .filter(|other| other.id != clip.id);
    let above: Vec<(Ticks, Ticks)> = match bench
        .project
        .timeline
        .main
        .clips
        .iter()
        .any(|c| c.id == clip.id)
    {
        true => above.map(|clip| (clip.start, end(clip))).collect(),
        false => Vec::new(),
    };
    let kinds = [
        (Flaw::Black, Code::BlackPicture, BLACK, "is black"),
        (Flaw::Frozen, Code::FrozenPicture, FLAWED, "stands still"),
        (Flaw::Dark, Code::DarkPicture, FLAWED, "is very dark"),
        (
            Flaw::Blurred,
            Code::BlurredPicture,
            FLAWED,
            "is very blurred",
        ),
    ];
    for (flaw, code, least, what) in kinds {
        let mut spans: Vec<(Ticks, Ticks)> = Vec::new();
        for fault in faults.iter().filter(|fault| fault.flaw == flaw) {
            if let Some(span) = clip.place_source(fault.from, fault.to) {
                join(&mut spans, span);
            }
        }
        let held = held.filter(|_| flaw == Flaw::Frozen);
        if let Some(span) = held {
            join(&mut spans, span);
        }
        for span in spans.into_iter().flat_map(|span| left_of(span, &above)) {
            if span.1.0 - span.0.0 >= least.0 {
                let length = seconds(Ticks(span.1.0 - span.0.0));
                let mut message = format!("the picture {what} for {length} s");
                if held.is_some_and(|(from, to)| from < span.1 && to > span.0) {
                    let file = bench.infos.get(&media).map_or(Ticks::ZERO, |i| i.duration);
                    let whole = seconds(file);
                    message.push_str(&format!(", because the file is over after {whole} s"));
                }
                bench.add(code, span, &[clip.id], message);
            }
        }
    }
}

fn repeats(bench: &mut Bench, films: &[(&Clip, Id)]) {
    for (index, (clip, media)) in films.iter().enumerate() {
        let Ok((from, to)) = clip.source_range() else {
            continue;
        };
        for (other, _) in films[..index].iter().filter(|(_, other)| other == media) {
            let Ok((start, stop)) = other.source_range() else {
                continue;
            };
            let common = (from.max(start), to.min(stop));
            // Above one another it is an effect.
            let together = clip.start < end(other) && other.start < end(clip);
            if together || common.1.0 - common.0.0 < REPEATED.0 {
                continue;
            }
            let Some(span) = clip.place_source(common.0, common.1) else {
                continue;
            };
            let first = other
                .place_source(common.0, common.1)
                .map_or(other.start, |s| s.0);
            let name = bench.name(*media);
            let message = format!(
                "{} s of {name} were shown at {} s already",
                seconds(Ticks(common.1.0 - common.0.0)),
                seconds(first)
            );
            bench.add(Code::RepeatedFootage, span, &[other.id, clip.id], message);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_left_uncovered_is_exact() {
        let span = |from: i64, to: i64| (Ticks(from), Ticks(to));
        assert_eq!(left_of(span(0, 10), &[]), [span(0, 10)]);
        assert_eq!(
            left_of(span(0, 10), &[span(3, 5)]),
            [span(0, 3), span(5, 10)]
        );
        assert_eq!(
            left_of(span(0, 10), &[span(3, 5), span(5, 12)]),
            [span(0, 3)]
        );
        assert_eq!(
            left_of(span(0, 10), &[span(10, 12), span(-3, 0)]),
            [span(0, 10)]
        );
        assert_eq!(left_of(span(0, 10), &[span(0, 10)]), []);
    }
}
