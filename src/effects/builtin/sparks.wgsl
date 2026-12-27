/* tomada effect
{
  "name": "sparks",
  "version": "1.1.0",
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
    { "name": "thickness", "type": "number", "label": "Thickness", "unit": "thousandths of the picture's height", "min": 0.5, "max": 20, "default": 5 },
    { "name": "ground", "type": "number", "label": "Ground", "unit": "how far down they bounce, with gravity above 0; 2 is none", "min": 0, "max": 2, "default": 2 }
  ]
}
*/

// Air slows a spark down: how far one of speed 1 has come.
fn gone(t: f32) -> f32 {
    return (1.0 - exp(-1.6 * t)) / 1.6;
}

// Where a spark thrown at `way` is that came to the ground before `t`, and
// how fast it is there. It leaps up again, twice, each time lower, then lies
// there; it slides on more slowly than it flew.
fn bounced(way: vec2f, t: f32, ground: f32, spring: f32) -> vec4f {
    let g = params.gravity;
    // When it landed: from a time that is surely late and close, nearer in
    // five steps. Only the way it was thrown counts, not the frame, so that
    // it does not tremble.
    var landed = sqrt(2.0 * (ground + max(-way.y, 0.0) / 1.6) / g);
    if (way.y < 0.0) {
        landed = min(landed, (sqrt(way.y * way.y + 2.0 * g * ground) - way.y) / g);
    } else if (1.6 * ground < way.y) {
        landed = min(landed, -log(max(1.0 - 1.6 * ground / way.y, 0.000001)) / 1.6);
    }
    var slowed = 1.0;
    var speed = 0.0;
    for (var i = 0; i < 5; i++) {
        slowed = exp(-1.6 * landed);
        speed = way.y * slowed + g * landed;
        let past = way.y * (1.0 - slowed) / 1.6 + 0.5 * g * landed * landed - ground;
        landed = max(landed - past / max(speed, 0.001), 0.0);
    }
    let since = max(t - landed, 0.0);
    let on = exp(-1.6 * since);
    let across = way.x * slowed * 0.6;
    let x = way.x * (1.0 - slowed) / 1.6 + across * (1.0 - on) / 1.6;
    var up = speed * spring;
    var left = since;
    if (left > 2.0 * up / g) {
        left -= 2.0 * up / g;
        up *= spring;
    }
    if (left > 2.0 * up / g) {
        return vec4f(x, ground, across * on, 0.0);
    }
    return vec4f(x, ground - left * (up - 0.5 * g * left), across * on, g * left - up);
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
    // How far down the ground is from where they start, which is never below it.
    let lands = params.ground < 2.0;
    let ground = max(params.ground - params.at.y, 0.0);
    // The air does not hold them up any more once they have bounced.
    let farthest = params.speed * select(gone(time), time, lands) + 0.5 * abs(params.gravity) * time * time + 8.0 * thick;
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
        var head = way * gone(time) + vec2f(0.0, 0.5 * params.gravity * time * time);
        var tail = way * gone(before) + vec2f(0.0, 0.5 * params.gravity * before * before);
        if (lands && params.gravity <= 0.0) {
            head.y = min(head.y, ground);
            tail.y = min(tail.y, ground);
        } else if (lands && head.y > ground) {
            let there = bounced(way, time, ground, 0.25 + 0.3 * random(own + vec2f(0.0, 4.0)));
            head = there.xy;
            tail = vec2f(head.x - 0.03 * there.z, min(head.y - 0.03 * there.w, ground));
        }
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
