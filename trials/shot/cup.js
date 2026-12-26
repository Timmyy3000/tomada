// The cup of cup.py again, for Baku: settings come in as params, the scene is left ready to be drawn.
const S = params;
const colour = t => [1, 3, 5].map(i => parseInt(t.slice(i, i + 2), 16) / 255).map(c => c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4).concat([1]);
const s = C.scene;
for (const o of Array.from(s.objects)) D.objects.remove(o, {do_unlink: true});
const glaze = D.materials.new('glaze');
glaze.use_nodes = true;
const p = glaze.node_tree.nodes.get('Principled BSDF');
p.inputs.get('Base Color').default_value = colour(S.cup_colour);
p.inputs.get('Roughness').default_value = 0.25;

const line = [[0, 0], [0.75, 0], [0.85, 0.08], [0.95, 1.8], [0.9, 1.85], [0.85, 1.8], [0.76, 0.16], [0, 0.12]], n = 96;
const verts = [], faces = [];
for (const [r, z] of line) for (let i = 0; i < n; i++) verts.push([r * Math.cos(2 * Math.PI * i / n), r * Math.sin(2 * Math.PI * i / n), z]);
for (let j = 0; j < line.length - 1; j++) for (let i = 0; i < n; i++) faces.push([j * n + i, j * n + (i + 1) % n, (j + 1) * n + (i + 1) % n, (j + 1) * n + i]);
const mesh = D.meshes.new('cup');
mesh.from_pydata(verts, [], faces);
mesh.update();
const cup = D.objects.new('cup', mesh);
s.collection.objects.link(cup);
bpy.ops.mesh.primitive_torus_add({location: [1.15, 0, 0.95], rotation: [Math.PI / 2, 0, 0], major_radius: 0.45, minor_radius: 0.09, major_segments: 64, minor_segments: 20});
const handle = C.active_object;
handle.parent = cup;
for (const o of [cup, handle]) {
  o.data.polygons.foreach_set('use_smooth', new Array(o.data.polygons.length).fill(true));
  o.data.materials.append(glaze);
}
for (const [place, power, size] of [[[3, -3, 5], 500, 2.5], [[-4, -2, 2.5], 180, 3]]) {
  const l = D.objects.new('light', D.lights.new('light', 'AREA'));
  l.data.energy = power; l.data.size = size; l.location = place;
  s.collection.objects.link(l);
  const aim = l.constraints.new('TRACK_TO');
  aim.target = cup; aim.track_axis = 'TRACK_NEGATIVE_Z'; aim.up_axis = 'UP_Y';
}
s.world = D.worlds.new('world');
const camera = D.objects.new('camera', D.cameras.new('camera'));
camera.location = [0, -7.2, 3]; camera.rotation_euler = [73.5 * Math.PI / 180, 0, 0];
s.collection.objects.link(camera);
s.camera = camera;

const frames = Math.round(S.seconds * S.fps);
const turn = cup.driver_add('rotation_euler', 2).driver;
turn.type = 'SCRIPTED';
turn.expression = `frame * ${2 * Math.PI * S.turns / frames}`;
const r = s.render;
r.engine = S.engine || 'CYCLES';
r.resolution_x = S.width; r.resolution_y = S.height; r.resolution_percentage = 100;
r.fps = S.fps; r.film_transparent = true;
r.image_settings.file_format = 'PNG'; r.image_settings.color_mode = 'RGBA'; r.image_settings.color_depth = '8';
s.view_settings.view_transform = 'Standard';
if (r.engine === 'CYCLES') { s.cycles.samples = S.samples; s.cycles.use_denoising = S.samples > 4; s.cycles.seed = 0; }
s.frame_start = 0; s.frame_end = frames - 1;
return {frames};
