"""A cup that turns, on nothing. Run by Blender: the settings come in as JSON, frames go out as PNG with transparency.

    blender -b --factory-startup --python cup.py -- settings.json <folder> [first last]
"""
import json
import math
import sys

import bpy

settings, folder, *some = sys.argv[sys.argv.index("--") + 1:]
S = json.load(open(settings, encoding="utf-8"))


def colour(text):
    # "#rrggbb" as it looks on a screen, to the linear light Blender counts in.
    parts = [int(text[i:i + 2], 16) / 255 for i in (1, 3, 5)]
    return [c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4 for c in parts] + [1.0]


def material(name, rgb, rough):
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    p = m.node_tree.nodes["Principled BSDF"]
    p.inputs["Base Color"].default_value = colour(rgb)
    p.inputs["Roughness"].default_value = rough
    return m


bpy.ops.wm.read_factory_settings(use_empty=True)
scene = bpy.context.scene
glaze = material("glaze", S["cup_colour"], 0.25)

# The wall is a line that is turned round the middle, so there is an inside too.
line = [(0, 0), (0.75, 0), (0.85, 0.08), (0.95, 1.8), (0.9, 1.85), (0.85, 1.8), (0.76, 0.16), (0, 0.12)]
steps = 96
verts = [(r * math.cos(a), r * math.sin(a), z) for r, z in line for a in (2 * math.pi * i / steps for i in range(steps))]
faces = [(j * steps + i, j * steps + (i + 1) % steps, (j + 1) * steps + (i + 1) % steps, (j + 1) * steps + i) for j in range(len(line) - 1) for i in range(steps)]
mesh = bpy.data.meshes.new("cup")
mesh.from_pydata(verts, [], faces)
mesh.shade_smooth()
cup = bpy.data.objects.new("cup", mesh)
scene.collection.objects.link(cup)
bpy.ops.mesh.primitive_torus_add(location=(1.15, 0, 0.95), rotation=(math.pi / 2, 0, 0), major_radius=0.45, minor_radius=0.09, major_segments=64, minor_segments=20)
handle = bpy.context.object
handle.parent = cup
bpy.ops.object.shade_smooth()
for thing in (cup, handle):
    thing.data.materials.append(glaze)

for place, power, size in (((3, -3, 5), 500, 2.5), ((-4, -2, 2.5), 180, 3)):
    light = bpy.data.objects.new("light", bpy.data.lights.new("light", "AREA"))
    light.data.energy, light.data.size, light.location = power, size, place
    scene.collection.objects.link(light)
    aim = light.constraints.new("TRACK_TO")
    aim.target, aim.track_axis, aim.up_axis = cup, "TRACK_NEGATIVE_Z", "UP_Y"
scene.world = bpy.data.worlds.new("world")
camera = bpy.data.objects.new("camera", bpy.data.cameras.new("camera"))
camera.location, camera.rotation_euler = (0, -7.2, 3.0), (math.radians(73.5), 0, 0)
scene.collection.objects.link(camera)
scene.camera = camera

frames = round(S["seconds"] * S["fps"])
# Each frame is worked out from its number alone, so any frame can be made alone.
turn = cup.driver_add("rotation_euler", 2).driver
turn.expression = f"frame * {2 * math.pi * S['turns'] / frames!r}"

r = scene.render
r.engine = S.get("engine", "CYCLES")
r.resolution_x, r.resolution_y, r.resolution_percentage = S["width"], S["height"], 100
r.fps, r.film_transparent = S["fps"], True
r.image_settings.file_format, r.image_settings.color_mode, r.image_settings.color_depth = "PNG", "RGBA", "8"
r.filepath = f"{folder}/"
scene.view_settings.view_transform = "Standard"
if r.engine == "CYCLES":
    scene.cycles.device, scene.cycles.samples, scene.cycles.use_denoising, scene.cycles.seed = "CPU", S["samples"], S["samples"] > 4, 0
scene.frame_start, scene.frame_end = (int(some[0]), int(some[1])) if some else (0, frames - 1)
bpy.ops.render.render(animation=True)
