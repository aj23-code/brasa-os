"""Renders Brasa's 3D wallpaper, the Ember orb, with Blender (Cycles), in a
dark and a light version. The other wallpapers are SVG (assets/wallpapers/).
Run inside the Nix container:

    blender -b --python tools/render_wallpapers.py -- --preview
    blender -b --python tools/render_wallpapers.py -- --final

--preview renders 480x270 with few samples into .cache/shots/wp3d/ (PNG).
--final renders 3840x2160 straight into assets/wallpapers/ember-orb-{dark,light}.jpg
(dithered 8-bit, so the smooth gradients don't band), which the wallpaper package
scales to each screen. The scene is built from code, so it renders again exactly.
"""

import math
import sys
from pathlib import Path

import bpy
from mathutils import Vector

ROOT = Path(__file__).resolve().parent.parent
ARGS = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
FINAL = "--final" in ARGS
ONLY = ARGS[ARGS.index("--only") + 1] if "--only" in ARGS else None
OUT = ROOT / ("assets/wallpapers" if FINAL else ".cache/shots/wp3d")

COAL = (0.010, 0.007, 0.006)
CREAM = (0.92, 0.86, 0.80)
EMBER = (0.80, 0.10, 0.006)
AMBER = (0.91, 0.36, 0.0)
HOT = (1.0, 0.55, 0.12)


def srgb(hexcode: str):
    """sRGB hex to the linear values Blender wants."""
    h = hexcode.lstrip("#")
    c = [int(h[i:i + 2], 16) / 255 for i in (0, 2, 4)]
    return tuple(x / 12.92 if x <= 0.04045 else ((x + 0.055) / 1.055) ** 2.4 for x in c)


# --- Scene plumbing -----------------------------------------------------------

def reset():
    bpy.ops.wm.read_factory_settings(use_empty=True)
    s = bpy.context.scene
    s.render.engine = "CYCLES"
    s.cycles.device = "CPU"
    s.cycles.samples = 384 if FINAL else 48
    s.cycles.use_denoising = True
    s.cycles.max_bounces = 16
    s.cycles.transmission_bounces = 16
    s.cycles.caustics_refractive = True
    s.render.resolution_x = 3840 if FINAL else 480
    s.render.resolution_y = 2160 if FINAL else 270
    s.render.resolution_percentage = 100
    s.render.film_transparent = False
    try:
        s.view_settings.view_transform = "AgX"
        s.view_settings.look = "AgX - Medium High Contrast"
    except TypeError:
        pass
    if FINAL:
        s.render.image_settings.file_format = "JPEG"
        s.render.image_settings.quality = 95
        s.render.dither_intensity = 1.0
    else:
        s.render.image_settings.file_format = "PNG"
    return s


def world(color, strength=1.0, seen=None):
    """Sky colour and light. `seen` = (colour, strength) the camera sees
    instead, so the backdrop can be bright while the fill light stays low."""
    w = bpy.data.worlds.new("World")
    bpy.context.scene.world = w
    try:
        w.use_nodes = True
    except AttributeError:
        pass
    nt = w.node_tree
    bg = nt.nodes.get("Background") or nt.nodes.new("ShaderNodeBackground")
    bg.inputs["Color"].default_value = (*color, 1)
    bg.inputs["Strength"].default_value = strength
    if seen:
        cam_bg = nt.nodes.new("ShaderNodeBackground")
        cam_bg.inputs["Color"].default_value = (*seen[0], 1)
        cam_bg.inputs["Strength"].default_value = seen[1]
        path = nt.nodes.new("ShaderNodeLightPath")
        mix = nt.nodes.new("ShaderNodeMixShader")
        out = nt.nodes.get("World Output") or nt.nodes.new("ShaderNodeOutputWorld")
        nt.links.new(path.outputs["Is Camera Ray"], mix.inputs[0])
        nt.links.new(bg.outputs[0], mix.inputs[1])
        nt.links.new(cam_bg.outputs[0], mix.inputs[2])
        nt.links.new(mix.outputs[0], out.inputs["Surface"])


def camera(loc, look_at, lens=50):
    cam = bpy.data.objects.new("Camera", bpy.data.cameras.new("Camera"))
    bpy.context.collection.objects.link(cam)
    cam.location = loc
    cam.data.lens = lens
    direction = Vector(look_at) - Vector(loc)
    cam.rotation_euler = direction.to_track_quat("-Z", "Y").to_euler()
    bpy.context.scene.camera = cam
    return cam


def area_light(loc, look_at, color, power, size=4.0, round_=False):
    data = bpy.data.lights.new("Area", "AREA")
    if round_:
        data.shape = "DISK"
    data.energy = power
    data.color = color
    data.size = size
    light = bpy.data.objects.new("Area", data)
    bpy.context.collection.objects.link(light)
    light.location = loc
    light.rotation_euler = (Vector(look_at) - Vector(loc)).to_track_quat("-Z", "Y").to_euler()
    return light


def material(name, **inputs):
    m = bpy.data.materials.new(name)
    try:
        m.use_nodes = True
    except AttributeError:
        pass
    p = m.node_tree.nodes.get("Principled BSDF")
    aliases = {"transmission": ["Transmission Weight", "Transmission"], "emission": ["Emission Color", "Emission"],
               "sheen": ["Sheen Weight", "Sheen"], "coat": ["Coat Weight", "Clearcoat"]}
    for key, value in inputs.items():
        names = aliases.get(key, [key.replace("_", " ").title()])
        for n in names:
            if n in p.inputs:
                v = value
                if isinstance(v, tuple) and len(v) == 3:
                    v = (*v, 1)
                p.inputs[n].default_value = v
                break
    return m


def glass(name, tint, roughness=0.04, ior=1.45):
    return material(name, base_color=tint, transmission=1.0, roughness=roughness, ior=ior)


def emitter(name, color, strength):
    return material(name, base_color=color, emission=color, emission_strength=strength)


def link(obj, mat=None):
    bpy.context.collection.objects.link(obj)
    if mat:
        obj.data.materials.append(mat)
    return obj


def mesh_object(name, verts, faces):
    me = bpy.data.meshes.new(name)
    me.from_pydata(verts, [], faces)
    me.update()
    return bpy.data.objects.new(name, me)


def backdrop(color_mat, size=60, wall=0.0):
    """A curved studio backdrop (floor sweeping up into a wall)."""
    verts, faces = [], []
    rows = 40
    for i in range(rows + 1):
        t = i / rows
        ang = t * math.pi / 2
        r = 8
        y = -size / 2 + t * size if t < 0.5 else 0
        z = 0
        if t < 0.5:
            y, z = -size / 2 + t * 2 * (size / 2), 0
        else:
            u = (t - 0.5) * 2
            y = r * math.sin(u * math.pi / 2)
            z = r * (1 - math.cos(u * math.pi / 2)) + u * size * 0.5
        verts += [(-size, y + wall, z), (size, y + wall, z)]
        if i:
            a = (i - 1) * 2
            faces.append((a, a + 1, a + 3, a + 2))
    obj = mesh_object("Backdrop", verts, faces)
    link(obj, color_mat)
    for p in obj.data.polygons:
        p.use_smooth = True
    return obj


def render(name, mode):
    OUT.mkdir(parents=True, exist_ok=True)
    path = OUT / f"{name}-{mode}.{'jpg' if FINAL else 'png'}"
    bpy.context.scene.render.filepath = str(path)
    bpy.ops.render.render(write_still=True)
    print(f"rendered {path}")


# --- Scenes ---------------------------------------------------------------------

def ember_orb(mode):
    """A glass sphere holding a glowing core, resting on stone."""
    reset()
    dark = mode == "dark"
    world(COAL if dark else CREAM, 0.4 if dark else 1.0)
    floor = material("Floor", base_color=srgb("#17110E") if dark else srgb("#E9DDD1"), roughness=0.32 if dark else 0.3)
    backdrop(floor)
    bpy.ops.mesh.primitive_uv_sphere_add(radius=1.6, location=(2.4, 0, 1.6), segments=96, ring_count=48)
    orb = bpy.context.active_object
    orb.data.materials.append(glass("Orb", srgb("#FFF1E6") if dark else srgb("#FFFFFF"), roughness=0.0, ior=1.5))
    for p in orb.data.polygons:
        p.use_smooth = True
    bpy.ops.mesh.primitive_ico_sphere_add(radius=0.34, location=(2.4, 0, 1.6), subdivisions=4)
    core = bpy.context.active_object
    core.data.materials.append(emitter("Core", (1.0, 0.42, 0.04), 14 if dark else 7))
    for p in core.data.polygons:
        p.use_smooth = True
    area_light((5, -4, 7), (2.4, 0, 1.5), (1.0, 0.92, 0.85), 250 if dark else 1500, size=5, round_=dark)
    area_light((-3, 6, 5), (2.4, 0, 1.5), HOT if dark else (1.0, 0.85, 0.7), 600 if dark else 600, size=4)
    camera((0, -14, 2.2), (0.9, 0, 1.5), lens=50)
    render("ember-orb", mode)


SCENES = {"ember-orb": ember_orb}

for name, build in SCENES.items():
    if ONLY and name != ONLY:
        continue
    for mode in ("dark", "light"):
        build(mode)
