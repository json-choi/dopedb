"""The app icon as a 3D scene.

    blender -b --factory-startup -P assets/brand/icon.py -- [name ...]

Renders the named versions of the icon, or all of them, into `assets/brand/renders`.
Afterwards `python3 scripts/icons.py` makes the files the app, the installers and the site
use. Everything is drawn from numbers here, so there is no .blend file. Made with Blender
5.2; a fast graphics card needs a minute.
"""

import math
import sys
from pathlib import Path

import bmesh
import bpy
import numpy as np
from mathutils import Matrix, Vector

RENDERS = Path(__file__).resolve().parent / "renders"
LIME = "#bfe91c"


# --- Shapes

def letter(width=0.80, height=0.88, corner=0.24, spread=0.055, count=720):
    """The middle line of the letter D. Its curvature never jumps, so that reflections
    flow around it without a break."""
    big = height / 2
    arcs = [(-width / 2 + corner, -big + corner, corner, 180, 270),
            (width / 2 - big, 0, big, -90, 90),
            (-width / 2 + corner, big - corner, corner, 90, 180)]
    raw = []
    for x, y, radius, first, last in arcs:
        turn = np.radians(np.linspace(first, last, 97))
        raw.append(np.stack([x + radius * np.cos(turn), y + radius * np.sin(turn)], 1))
    raw = np.vstack([*raw, raw[0][:1]])
    way = np.concatenate([[0], np.cumsum(np.linalg.norm(np.diff(raw, axis=0), axis=1))])
    at = np.linspace(0, way[-1], count, endpoint=False)
    even = np.stack([np.interp(at, way, raw[:, k]) for k in (0, 1)], 1)
    turns = np.fft.fftfreq(count, way[-1] / count)
    soft = np.exp(-2 * (math.pi * spread * turns) ** 2)
    smooth = np.real(np.fft.ifft(np.fft.fft(even, axis=0) * soft[:, None], axis=0))
    return smooth * np.array([width, height]) / np.ptp(smooth, axis=0)


def ellipse(a, b, count=720):
    turn = np.linspace(0, 2 * math.pi, count, endpoint=False)
    return np.stack([a * np.cos(turn), b * np.sin(turn)], 1)


def add(name, points, faces, material):
    mesh = bpy.data.meshes.new(name)
    mesh.from_pydata(np.asarray(points).tolist(), [], np.asarray(faces).tolist())
    mesh.polygons.foreach_set("use_smooth", [True] * len(mesh.polygons))
    mesh.materials.append(material)
    item = bpy.data.objects.new(name, mesh)
    bpy.context.scene.collection.objects.link(item)
    return item


def grid(rows, columns):
    """The faces between the points of a net that closes in both directions."""
    i, j = np.meshgrid(np.arange(rows), np.arange(columns), indexing="ij")
    at = lambda row, column: (row % rows) * columns + column % columns
    return np.stack([at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)], -1).reshape(-1, 4)


def sweep(name, path, radius, material, around=72):
    """A tube along a closed path in its own plane."""
    ahead = np.roll(path, -1, 0) - np.roll(path, 1, 0)
    ahead /= np.linalg.norm(ahead, axis=1, keepdims=True)
    out = np.stack([ahead[:, 1], -ahead[:, 0]], 1)
    turn = np.linspace(0, 2 * math.pi, around, endpoint=False)
    flat = path[:, None, :] + radius * np.cos(turn)[None, :, None] * out[:, None, :]
    up = np.broadcast_to(radius * np.sin(turn)[None, :], flat.shape[:2])
    return add(name, np.concatenate([flat, up[..., None]], 2).reshape(-1, 3), grid(len(path), around), material)


def tile(material, half, soft=0.045):
    """The rounded square of an app icon."""
    turn = np.linspace(0, 2 * math.pi, 384, endpoint=False)
    edge = lambda s: np.stack([s * np.sign(f(turn)) * np.abs(f(turn)) ** 0.4 for f in (np.cos, np.sin)], 1)
    mesh = bmesh.new()
    low, high = ([mesh.verts.new((x, y, z)) for x, y in edge(half)] for z in (-0.16, 0))
    mesh.faces.new(low[::-1]), mesh.faces.new(high)
    for k in range(len(low)):
        n = (k + 1) % len(low)
        mesh.faces.new((low[k], low[n], high[n], high[k]))
    data = bpy.data.meshes.new("tile")
    mesh.to_mesh(data), mesh.free()
    data.materials.append(material)
    data.polygons.foreach_set("use_smooth", [True] * len(data.polygons))
    item = bpy.data.objects.new("tile", data)
    bpy.context.scene.collection.objects.link(item)
    bevel = item.modifiers.new("bevel", "BEVEL")
    bevel.width, bevel.segments, bevel.limit_method, bevel.harden_normals = soft, 8, "ANGLE", True
    return item


def ball(name, radius, at, material):
    bpy.ops.mesh.primitive_uv_sphere_add(radius=radius, location=at, segments=96, ring_count=48)
    item = bpy.context.object
    item.name = name
    item.data.materials.append(material)
    bpy.ops.object.shade_smooth()
    return item


def around(axis, degrees):
    return Matrix.Rotation(math.radians(degrees), 4, axis)


# --- Materials and light

def linear(color):
    parts = [int(color[i:i + 2], 16) / 255 for i in (1, 3, 5)]
    return [c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4 for c in parts] + [1.0]


def paint(name, color, rough=0.25, glow=0.0, **more):
    material = bpy.data.materials.new(name)
    material.use_nodes = True
    slots = material.node_tree.nodes["Principled BSDF"].inputs
    values = {"Base Color": linear(color), "Roughness": rough, "Emission Color": linear(color), "Emission Strength": glow, **more}
    for slot, value in values.items():
        slots[slot].default_value = value
    return material


def glaze():
    """What the letter is made of: a little translucent under a clear coat."""
    body = paint("glaze", LIME, 0.22, 0.06, **{"Coat Weight": 1.0, "Coat Roughness": 0.015, "Subsurface Weight": 0.25, "Subsurface Scale": 0.12})
    body.node_tree.nodes["Principled BSDF"].inputs["Subsurface Radius"].default_value = [max(c, 0.05) for c in linear(LIME)[:3]]
    return body


def steel(glow):
    return paint("steel", "#ffffff", 0.09, glow, Metallic=1.0)


def pearl():
    return paint("pearl", "#f4f7f0", 0.10, 0.12, **{"Coat Weight": 1.0, "Subsurface Weight": 0.4, "Subsurface Scale": 0.12})


def felt(inside, outside, at):
    """The color of the tile, which falls off from one point and is partly its own light."""
    material = paint("tile", outside, 0.5)
    tree = material.node_tree
    place, off, far, ramp = (tree.nodes.new(f"ShaderNode{kind}") for kind in ("NewGeometry", "VectorMath", "VectorMath", "ValToRGB"))
    off.operation, off.inputs[1].default_value, far.operation = "SUBTRACT", (*at, 0), "LENGTH"
    for stop, color in zip(ramp.color_ramp.elements, (inside, outside)):
        stop.color = linear(color)
    shader = tree.nodes["Principled BSDF"]
    shader.inputs["Emission Strength"].default_value = 0.42
    tree.links.new(place.outputs["Position"], off.inputs[0])
    tree.links.new(off.outputs[0], far.inputs[0])
    tree.links.new(far.outputs["Value"], ramp.inputs[0])
    tree.links.new(ramp.outputs[0], shader.inputs["Base Color"])
    tree.links.new(ramp.outputs[0], shader.inputs["Emission Color"])
    return material


def softbox(at, toward, wide, high, power, color="#ffffff"):
    """A lamp that fades toward its edges, so that its reflection has no corners."""
    data = bpy.data.lights.new("softbox", "AREA")
    data.shape, data.size, data.size_y, data.energy, data.color = "RECTANGLE", wide, high, power, linear(color)[:3]
    item = bpy.data.objects.new("softbox", data)
    bpy.context.scene.collection.objects.link(item)
    item.location, item.visible_camera = at, False
    item.rotation_euler = (Vector(toward) - Vector(at)).to_track_quat("-Z", "Y").to_euler()
    data.use_nodes = True
    tree = data.node_tree
    place, parts = tree.nodes.new("ShaderNodeNewGeometry"), tree.nodes.new("ShaderNodeSeparateXYZ")
    tree.links.new(place.outputs["Parametric"], parts.inputs[0])

    def math_node(kind, *values):
        node = tree.nodes.new("ShaderNodeMath")
        node.operation = kind
        for slot, value in enumerate(values):
            if isinstance(value, (int, float)):
                node.inputs[slot].default_value = value
            else:
                tree.links.new(value, node.inputs[slot])
        return node.outputs[0]

    fades = []
    for axis in (0, 1):
        off = math_node("SUBTRACT", math_node("MULTIPLY", parts.outputs[axis], 2.0), 1.0)
        fades.append(math_node("SUBTRACT", 1.0, math_node("MULTIPLY", off, off)))
    shine = next(node for node in tree.nodes if node.type == "EMISSION")
    tree.links.new(math_node("MULTIPLY", math_node("MULTIPLY", *fades), 2.0), shine.inputs["Strength"])


def sky():
    """What shiny things mirror where no lamp stands: brighter above than below."""
    tree = bpy.context.scene.world.node_tree
    way, parts, ramp, lift = (tree.nodes.new(f"ShaderNode{kind}") for kind in ("TexCoord", "SeparateXYZ", "ValToRGB", "MapRange"))
    for stop, at, color in zip(ramp.color_ramp.elements, (0.30, 0.95), ("#20271c", "#ffffff")):
        stop.position, stop.color = at, linear(color)
    lift.inputs["From Min"].default_value = -1
    tree.links.new(way.outputs["Generated"], parts.inputs[0])
    tree.links.new(parts.outputs["Y"], lift.inputs["Value"])
    tree.links.new(lift.outputs["Result"], ramp.inputs[0])
    tree.links.new(ramp.outputs[0], tree.nodes["Background"].inputs[0])
    tree.nodes["Background"].inputs[1].default_value = 0.55


def studio(z):
    """The lamps around an object, at the height of its middle."""
    middle = (0, 0, z)
    sky()
    softbox((-3.0, 3.6, 3.9 + z), middle, 3.2, 3.2, 290)
    softbox((0.6, 5.2, 0.3 + z), middle, 7.0, 3.0, 165, "#f7ffe8")
    softbox((4.6, 0.6, 0.2 + z), middle, 2.6, 5.0, 90, "#f4ffd6")
    softbox((-1.4, -4.6, 1.7 + z), middle, 5.0, 1.4, 65, "#b9d0ff")


# --- Scenes

def start():
    bpy.ops.wm.read_factory_settings(use_empty=True)
    scene = bpy.context.scene
    scene.render.engine = "CYCLES"
    cycles = bpy.context.preferences.addons["cycles"].preferences
    for kind in ("METAL", "OPTIX", "CUDA", "HIP", "ONEAPI"):
        try:
            cycles.compute_device_type = kind
        except TypeError:
            continue
        cycles.get_devices()
        for device in cycles.devices:
            device.use = device.type == kind
        scene.cycles.device = "GPU"
        break
    scene.cycles.samples, scene.cycles.adaptive_threshold = 256, 0.01
    scene.cycles.use_denoising, scene.cycles.denoiser = True, "OPENIMAGEDENOISE"
    scene.cycles.max_bounces = 16
    scene.render.resolution_x, scene.render.resolution_y, scene.render.film_transparent = 1024, 1024, True
    scene.render.image_settings.file_format, scene.render.image_settings.color_mode = "PNG", "RGBA"
    scene.view_settings.view_transform = "Khronos PBR Neutral"
    scene.world = bpy.data.worlds.new("world")
    scene.world.use_nodes = True
    scene.world.node_tree.nodes["Background"].inputs[1].default_value = 0


def eye(far, wide):
    """Looks down the third axis at a piece of the world whose longer side is `wide`."""
    data = bpy.data.cameras.new("eye")
    data.lens = data.sensor_width * far / wide
    item = bpy.data.objects.new("eye", data)
    item.location = (0, 0, far)
    bpy.context.scene.collection.objects.link(item)
    bpy.context.scene.camera = item


def the_d(at, size=(0.80, 0.88), thick=0.158):
    item = sweep("letter", letter(*size), thick, glaze())
    item.matrix_world = Matrix.Translation(at) @ around("X", -12) @ around("Y", -24)


def icon(half=0.985, a=0.80, b=0.66, thin=0.031, bead=0.112, shine=0.06, **d):
    """The letter, a ring around it and a pearl on the ring, on their tile."""
    start()
    tile(felt("#6c8054", "#1b2214", (-0.30, 0.50)), half)
    the_d((-0.03, 0.01, 0.52), **d)
    plane = Matrix.Translation((0, 0, 0.52)) @ around("Z", 25) @ around("X", -61)
    halo = sweep("halo", ellipse(a, b), thin, steel(shine), 48)
    halo.matrix_world, halo.visible_glossy = plane, False
    turn = math.radians(23)
    ball("pearl", bead, plane @ Vector((a * math.cos(turn), b * math.sin(turn), 0)), pearl())
    studio(0.5)
    eye(80 / 18, 2)


def icon_small():
    """For 16 to 32 pixels, where the ring would be thinner than a pixel."""
    icon(a=0.79, b=0.65, thin=0.05, bead=0.15, shine=0.45, size=(0.80, 0.90), thick=0.175)


def icon_square():
    """For systems that cut the corners themselves."""
    icon(half=1.4)


SCENES = {"icon": icon, "icon-small": icon_small, "icon-square": icon_square}

if __name__ == "__main__":
    wanted = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
    for name in wanted or SCENES:
        SCENES[name]()
        bpy.context.scene.render.filepath = str(RENDERS / f"{name}.png")
        bpy.ops.render.render(write_still=True)
