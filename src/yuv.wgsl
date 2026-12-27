// A decoder's planes to RGB8, in the whole numbers of src/yuv.rs.

struct Shape {
  black: i32, light: i32, red: i32, green_red: i32,
  green_blue: i32, blue: i32, shift: u32, across: u32,
  down: u32, p0: u32, p1: u32, p2: u32,
};
@group(0) @binding(0) var<uniform> s: Shape;
@group(0) @binding(1) var light: texture_2d<u32>;
@group(0) @binding(2) var first: texture_2d<u32>;
@group(0) @binding(3) var second: texture_2d<u32>;
// Where to read and with what weight, so many for each column and for each row.
@group(0) @binding(4) var<storage, read> across: array<vec2<i32>>;
@group(0) @binding(5) var<storage, read> down: array<vec2<i32>>;

@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
  return vec4f(f32(i32(i & 1u) * 4 - 1), f32(i32(i >> 1u) * 4 - 1), 0.0, 1.0);
}

@fragment fn fs(@builtin(position) at: vec4f) -> @location(0) vec4f {
  let x = u32(at.x);
  let y = u32(at.y);
  let l = (min((i32(textureLoad(light, vec2u(x, y), 0).r) * 16384) >> s.shift, 32767) * 4096 + 512) >> 10u;
  var c = vec2i(512 - (128 << 19));
  for (var j = 0u; j < s.down; j++) {
    let row = down[y * s.down + j];
    var line = vec2i(0);
    for (var i = 0u; i < s.across; i++) {
      let column = across[x * s.across + i];
      let place = vec2i(column.x, row.x);
      line += vec2i(i32(textureLoad(first, place, 0).r), i32(textureLoad(second, place, 0).r)) * column.y;
    }
    c += min(line >> vec2u(s.shift), vec2i(32767)) * row.y;
  }
  c = c >> vec2u(10u);
  let k = (l - s.black) * s.light + (1 << 21);
  let rgb = clamp(vec3i(k + c.y * s.red, k + c.y * s.green_red + c.x * s.green_blue, k + c.x * s.blue), vec3i(0), vec3i((1 << 30) - 1)) >> vec3u(22u);
  return vec4f(vec3f(rgb) / 255.0, 1.0);
}
