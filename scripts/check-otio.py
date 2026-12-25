#!/usr/bin/env python3
"""Opens a timeline with OpenTimelineIO's own library and prints where it puts everything.

Usage: check-otio.py cut.otio    Needs: pip install opentimelineio
A line for a clip: track, first frame, frames, first frame of its source, speed, name.
Fails on anything the library does not know or cannot place.
"""
import sys

import opentimelineio as otio


def walk(composition, path):
    for n, child in enumerate(composition):
        if isinstance(child, otio.schema.Clip):
            placed = composition.range_of_child_at_index(n)
            speed = 1.0
            for effect in child.effects:
                if not isinstance(effect, otio.schema.LinearTimeWarp):
                    sys.exit(f"unknown effect on {child.name}")
                speed *= effect.time_scalar
            child.media_reference  # raises when the active one is not there
            source = child.source_range.start_time.value
            print(f"{path}: {placed.start_time.value:g} +{placed.duration.value:g} from {source:g} x{speed:g} {child.name}")
        elif isinstance(child, otio.schema.Transition):
            print(f"{path}: {child.name} -{child.in_offset.value:g} +{child.out_offset.value:g}")
        elif isinstance(child, (otio.schema.Track, otio.schema.Stack)):
            if isinstance(child, otio.schema.Stack):
                placed = composition.range_of_child_at_index(n)
                print(f"{path}: {placed.start_time.value:g} +{placed.duration.value:g} {child.name}")
            walk(child, f"{path}/{child.name}" + ("" if child.enabled else " (off)"))
        elif not isinstance(child, otio.schema.Gap):
            sys.exit(f"unknown part in {path}")


timeline = otio.adapters.read_from_file(sys.argv[1])
print(f"{timeline.name}: {timeline.duration().value:g} at {timeline.duration().rate:g}")
walk(timeline.tracks, "")
for marker in timeline.tracks.markers:
    print(f"marker: {marker.marked_range.start_time.value:g} {marker.color} {marker.name}")
