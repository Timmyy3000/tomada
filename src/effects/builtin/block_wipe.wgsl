/* tomada effect
{
  "name": "block_wipe",
  "version": "1.0.0",
  "description": "The next picture comes in through a grid of blocks that open one after another, each growing from its middle.",
  "use_when": "A clear, graphic change of place or subject, on a beat. Half a second to a second suits it. Few large blocks feel calm, many small ones busy.",
  "fails_when": "Between two pictures that look alike, where it reads as a fault. In quiet or intimate scenes: use a dissolve or a straight cut.",
  "kind": "transition",
  "inputs": ["picture", "seed"],
  "params": [
    { "name": "blocks", "type": "number", "label": "Blocks", "unit": "across the frame", "min": 1, "max": 40, "default": 8 },
    { "name": "direction", "type": "choice", "label": "Direction", "choices": ["right", "left", "down", "up", "outward"], "default": "right" },
    { "name": "scatter", "type": "number", "label": "Scatter", "unit": "0 opens them in order, 1 at random", "min": 0, "max": 1, "default": 0.35 },
    { "name": "overlap", "type": "number", "label": "Overlap", "unit": "how much of the whole time one block takes to open", "min": 0.05, "max": 1, "default": 0.4 }
  ]
}
*/

fn effect(uv: vec2f) -> vec4f {
    // As near to square as the frame allows, and always whole blocks.
    let across = max(round(params.blocks), 1.0);
    let grid = vec2f(across, max(round(size.y * across / size.x), 1.0));
    let cell = size / grid;
    let block = clamp(floor(uv * grid), vec2f(0.0), grid - 1.0);

    // When this block's turn comes, from 0 to 1.
    let at = block / max(grid - 1.0, vec2f(1.0));
    var turn = at.x;
    if (params.direction == DIRECTION_LEFT) {
        turn = 1.0 - at.x;
    } else if (params.direction == DIRECTION_DOWN) {
        turn = at.y;
    } else if (params.direction == DIRECTION_UP) {
        turn = 1.0 - at.y;
    } else if (params.direction == DIRECTION_OUTWARD) {
        turn = min(length((at - 0.5) * size) / length(size * 0.5), 1.0);
    }
    turn = mix(turn, random(block + floor(seed * 4096.0)), params.scatter);

    // It opens from its middle, faster at first, by a part of a pixel at a time.
    let start = turn * (1.0 - params.overlap);
    let way = clamp((progress - start) / params.overlap, 0.0, 1.0);
    let open = 1.0 - (1.0 - way) * (1.0 - way);
    let beside = abs(uv * size - (block + 0.5) * cell);
    let edge = open * (cell * 0.5 + 1.0) - 0.5 - beside;
    let cover = clamp(edge.x + 0.5, 0.0, 1.0) * clamp(edge.y + 0.5, 0.0, 1.0);
    return unpremultiply(mix(premultiply(before(uv)), premultiply(after(uv)), cover));
}
