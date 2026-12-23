import type { LiveFrame, LiveSource } from "./frames";

const VERTEX = `#version 300 es
out vec2 at;
void main() {
  vec2 p = vec2((gl_VertexID << 1) & 2, gl_VertexID & 2);
  at = vec2(p.x, 1.0 - p.y);
  gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}`;
const FRAGMENT = `#version 300 es
precision highp float;
uniform sampler2D frame;
in vec2 at;
out vec4 color;
void main() { color = vec4(texture(frame, at).rgb, 1.0); }`;

/** Draws live frames into a canvas. Its CSS size is the viewer's; its own size follows the frames. */
export class LiveView {
  private gl: WebGL2RenderingContext | null = null;
  private size = "";
  private program: WebGLProgram | null = null;
  private texture: WebGLTexture | null = null;

  constructor(
    private readonly canvas: HTMLCanvasElement,
    private readonly source: LiveSource,
    /** The page lost the canvas's picture (false), or can draw it again (true). */
    private readonly changed: (works: boolean) => void = () => {},
  ) {
    canvas.addEventListener("webglcontextlost", this.lost);
    canvas.addEventListener("webglcontextrestored", this.back);
    this.start();
  }

  /** Whether this page can draw at all. */
  get works(): boolean {
    return this.gl !== null;
  }

  private readonly lost = (e: Event) => {
    // Without this the browser never gives it back.
    e.preventDefault();
    this.gl = this.program = this.texture = null;
    this.changed(false);
  };

  private readonly back = () => {
    this.start();
    if (this.gl) this.changed(true);
  };

  private readonly start = () => {
    const gl = this.canvas.getContext("webgl2", { antialias: false, alpha: false, depth: false });
    if (!gl) return;
    const program = gl.createProgram();
    for (const [type, text] of [[gl.VERTEX_SHADER, VERTEX], [gl.FRAGMENT_SHADER, FRAGMENT]] as const) {
      const shader = gl.createShader(type);
      if (!shader) return;
      gl.shaderSource(shader, text);
      gl.compileShader(shader);
      gl.attachShader(program, shader);
      // It goes with the program.
      gl.deleteShader(shader);
    }
    gl.linkProgram(program);
    if (!gl.getProgramParameter(program, gl.LINK_STATUS)) return;
    gl.useProgram(program);
    this.program = program;
    this.texture = gl.createTexture();
    gl.bindTexture(gl.TEXTURE_2D, this.texture);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    this.size = "";
    this.gl = gl;
    this.source.forget();
  };

  /** Show the frame that is due, if there is a new one. Call it once per animation frame. */
  tick(): LiveFrame | null {
    const gl = this.gl;
    if (!gl) return null;
    const frame = this.source.take((f, pixels) => {
      const size = `${f.width}x${f.height}`;
      if (size === this.size) gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, f.width, f.height, gl.RGBA, gl.UNSIGNED_BYTE, pixels);
      else gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, f.width, f.height, 0, gl.RGBA, gl.UNSIGNED_BYTE, pixels);
      this.size = size;
    });
    // Nothing is drawn, and the canvas is not touched, unless the frame came whole: the last right picture stays.
    if (!frame) return null;
    if (this.canvas.width !== frame.width || this.canvas.height !== frame.height) {
      this.canvas.width = frame.width;
      this.canvas.height = frame.height;
    }
    gl.viewport(0, 0, frame.width, frame.height);
    gl.drawArrays(gl.TRIANGLES, 0, 3);
    return frame;
  }

  close() {
    this.canvas.removeEventListener("webglcontextlost", this.lost);
    this.canvas.removeEventListener("webglcontextrestored", this.back);
    // The canvas stays, with its last picture on it, and may get another view.
    this.gl?.deleteTexture(this.texture);
    this.gl?.deleteProgram(this.program);
    this.gl = this.program = this.texture = null;
  }
}
