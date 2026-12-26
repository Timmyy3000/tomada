"""A toy robot that drops in front of a green cloth, lands at 2 s and turns. Free to use: all of it is made here.

    blender -b --factory-startup -P object.py -- <folder> <first> <last>
"""
import math, sys
import bpy

folder, first, last = sys.argv[sys.argv.index("--") + 1:]
bpy.ops.wm.read_factory_settings(use_empty=True)
s = bpy.context.scene


def paint(name, rgb, rough, metal=0.0):
    m = bpy.data.materials.new(name); m.use_nodes = True
    p = m.node_tree.nodes["Principled BSDF"]
    p.inputs["Base Color"].default_value, p.inputs["Roughness"].default_value, p.inputs["Metallic"].default_value = (*rgb, 1), rough, metal
    return m


red, steel, dark, white = paint("red", (0.55, 0.05, 0.03), 0.3), paint("steel", (0.75, 0.75, 0.78), 0.2, 1), paint("dark", (0.02, 0.02, 0.025), 0.4), paint("white", (0.8, 0.78, 0.7), 0.4)
cloth = paint("cloth", (0.0, 0.36, 0.055), 0.9)
root = bpy.data.objects.new("robot", None); s.collection.objects.link(root)


def part(made, m, smooth=True):
    o = bpy.context.object; o.data.materials.append(m); o.parent = root
    if smooth: bpy.ops.object.shade_smooth()
    return o


def box(at, size, m, turn=(0, 0, 0)):
    bpy.ops.mesh.primitive_cube_add(size=1, location=at, rotation=turn); o = bpy.context.object; o.scale = size
    bpy.ops.object.transform_apply(location=False, rotation=False)
    b = o.modifiers.new("round", "BEVEL"); b.width, b.segments = 0.08, 5
    return part(None, m)


def rod(at, r, h, m, turn=(0, 0, 0)):
    bpy.ops.mesh.primitive_cylinder_add(radius=r, depth=h, location=at, rotation=turn, vertices=48); return part(None, m)


def ball(at, r, m):
    bpy.ops.mesh.primitive_uv_sphere_add(radius=r, location=at, segments=48, ring_count=24); return part(None, m)


box((0, 0, 1.25), (1.1, 0.75, 1.1), red); box((0, 0, 2.2), (0.85, 0.7, 0.65), steel); box((0, -0.38, 1.3), (0.6, 0.06, 0.5), white)
for x in (-1, 1):
    ball((x * 0.2, -0.36, 2.25), 0.11, dark); rod((x * 0.3, 0, 0.45), 0.14, 0.7, steel); box((x * 0.3, -0.1, 0.1), (0.42, 0.7, 0.2), dark)
    rod((x * 0.75, 0, 1.35), 0.1, 0.9, steel, (0, x * -0.5, 0)); ball((x * 0.98, 0, 0.93), 0.18, red)
rod((0.18, 0, 2.8), 0.012, 0.6, dark, (0, 0.2, 0)); ball((0.24, 0, 3.1), 0.06, red); rod((-0.2, 0, 2.7), 0.008, 0.45, dark, (0, -0.3, 0))

# The cloth: a wall that bends into the floor.
line = [(-6, 0)] + [(1.6 + 1.4 * math.sin(a), 1.4 - 1.4 * math.cos(a)) for a in [i * math.pi / 32 for i in range(17)]] + [(3, 9)]
verts = [(x, y, z) for y, z in line for x in (-9, 9)]
mesh = bpy.data.meshes.new("cloth"); mesh.from_pydata(verts, [], [(2 * i, 2 * i + 1, 2 * i + 3, 2 * i + 2) for i in range(len(line) - 1)]); mesh.shade_smooth()
c = bpy.data.objects.new("cloth", mesh); c.data.materials.append(cloth); s.collection.objects.link(c)

FPS = 25
for f in range(0, 201):
    t = f / FPS
    fall = max(0.0, 5.0 - 0.5 * 10 * max(0, t - 1.0) ** 2) if t < 2 else 0.0
    bounce = 0.35 * abs(math.sin((t - 2) * 6)) * math.exp(-(t - 2) * 3) if t >= 2 else 0
    root.location = (0, 0, fall + bounce); root.keyframe_insert("location", frame=f)
    root.rotation_euler = (0, 0, -0.35 + 0.7 * (0.5 - 0.5 * math.cos(max(0, t - 2.6) * 0.9))); root.keyframe_insert("rotation_euler", frame=f)
for place, power, size in (((4, -5, 6), 700, 3), ((-5, -4, 4), 350, 4), ((0, -3, 8), 500, 6)):
    l = bpy.data.objects.new("light", bpy.data.lights.new("light", "AREA")); l.data.energy, l.data.size, l.location = power, size, place; s.collection.objects.link(l)
    k = l.constraints.new("TRACK_TO"); k.target, k.track_axis, k.up_axis = root, "TRACK_NEGATIVE_Z", "UP_Y"
s.world = bpy.data.worlds.new("world")
cam = bpy.data.objects.new("cam", bpy.data.cameras.new("cam")); cam.location, cam.rotation_euler = (0, -8.5, 2.2), (math.radians(86), 0, 0); cam.data.lens = 48
s.collection.objects.link(cam); s.camera = cam
r = s.render; r.engine = "CYCLES"; r.resolution_x, r.resolution_y, r.resolution_percentage = 1280, 720, 100; r.fps = FPS
r.use_motion_blur, r.motion_blur_shutter = True, 0.5
s.cycles.device, s.cycles.samples, s.cycles.use_denoising, s.cycles.max_bounces = "CPU", 16, True, 4
s.view_settings.view_transform = "Standard"; r.image_settings.file_format = "PNG"; r.filepath = folder + "/"
s.frame_start, s.frame_end = int(first), int(last)
bpy.ops.render.render(animation=True)
