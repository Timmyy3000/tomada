/* tomada effect
{
  "name": "sparks",
  "version": "1.0.0",
  "description": "One burst of glowing sparks from a point, which fly out, fall and go out.",
  "use_when": "A hit, a switch, something landing or breaking. The burst begins when the layer it is on begins, so moving the layer's start moves the burst; for a second one add another layer.",
  "fails_when": "On a video clip the time is the clip's source time, so the burst begins with the source and is often over before the clip starts: put it on a layer. Keys on a param change all sparks at once, also those already flying.",
  "kind": "generator",
  "inputs": ["time", "seed"],
  "params": [
    { "name": "at", "type": "point", "label": "From", "unit": "fraction of the picture", "min": -0.5, "max": 1.5, "default": { "x": 0.5, "y": 0.5 } },
    { "name": "color", "type": "color", "label": "Colour", "default": "#ff9a2e" },
    { "name": "count", "type": "number", "label": "Sparks", "unit": "how many", "min": 1, "max": 200, "default": 120 },
    { "name": "speed", "type": "number", "label": "Speed", "unit": "picture heights a second", "min": 0, "max": 5, "default": 1.2 },
    { "name": "direction", "type": "number", "label": "Direction", "unit": "degrees clockwise from straight up", "min": -360, "max": 360, "default": 0 },
    { "name": "spread", "type": "number", "label": "Spread", "unit": "degrees: 360 is to all sides", "min": 0, "max": 360, "default": 360 },
    { "name": "gravity", "type": "number", "label": "Gravity", "unit": "heights a second, each second; below 0 they rise", "min": -5, "max": 5, "default": 0.9 },
    { "name": "life", "type": "number", "label": "Life", "unit": "seconds the longest one glows", "min": 0.1, "max": 10, "default": 1.6 },
    { "name": "heat", "type": "number", "label": "Heat", "unit": "how white they are at first; 0 is their own colour", "min": 0, "max": 1, "default": 0.35 },
    { "name": "thickness", "type": "number", "label": "Thickness", "unit": "thousandths of the picture's height", "min": 0.5, "max": 20, "default": 5 }
  ]
}
*/

// Air slows a spark down: how far one of speed 1 has come.
fn gone(t: f32) -> f32 {
    return (1.0 - exp(-1.6 * t)) / 1.6;
}

// Where a spark is follows from its number, the seed and the time alone, so
// every frame can be drawn by itself.
fn effect(uv: vec2f) -> vec4f {
    if (time < 0.0 || time >= params.life) {
        return vec4f(0.0);
    }
    // In picture heights from where they start.
    let p = (uv - params.at) * size / size.y;
    let thick = params.thickness / 1000.0;
    let farthest = params.speed * gone(time) + 0.5 * abs(params.gravity) * time * time + 8.0 * thick;
    if (dot(p, p) > farthest * farthest) {
        return vec4f(0.0);
    }
    let pixel = 1.0 / size.y;
    // As long a streak as an open shutter leaves.
    let before = max(time - 0.03, 0.0);
    var light = vec3f(0.0);
    for (var i = 0; i < 200; i++) {
        if (f32(i) >= params.count) {
            break;
        }
        let own = vec2f(f32(i), seed * 4096.0);
        let lives = params.life * (0.35 + 0.65 * random(own));
        if (time >= lives) {
            continue;
        }
        let turn = radians(params.direction + (random(own + vec2f(0.0, 1.0)) - 0.5) * params.spread);
        let way = vec2f(sin(turn), -cos(turn)) * params.speed * (0.2 + 0.8 * sqrt(random(own + vec2f(0.0, 2.0))));
        let head = way * gone(time) + vec2f(0.0, 0.5 * params.gravity * time * time);
        let tail = way * gone(before) + vec2f(0.0, 0.5 * params.gravity * before * before);
        // How far this pixel is from the streak.
        let streak = head - tail;
        let on = clamp(dot(p - tail, streak) / max(dot(streak, streak), 0.0000001), 0.0, 1.0);
        let away = length(p - tail - streak * on);
        let age = time / lives;
        let wide = thick * (0.5 + 0.7 * random(own + vec2f(0.0, 3.0))) * (1.0 - 0.6 * age);
        if (away > 7.0 * wide + pixel) {
            continue;
        }
        let core = 1.0 - smoothstep(0.35 * wide, 0.5 * wide + pixel, away);
        let halo = 0.35 * exp(-away * away / (4.0 * wide * wide));
        // White hot at first, as far as asked for, then in its colour. It flickers as it goes out.
        let hot = mix(params.color, vec3f(1.0), params.heat * (1.0 - age) * (1.0 - age));
        let flicker = 1.0 - 0.6 * age * random(vec2f(f32(i) + 300.0, floor(time * 30.0)));
        light += (hot * core + params.color * halo) * (1.0 - age * age) * flicker;
    }
    // Brighter to the eye without growing pale: all three by the same.
    let most = max(light.r, max(light.g, light.b));
    return vec4f(light / max(most, 0.0001), 1.0 - exp(-3.0 * most));
}
