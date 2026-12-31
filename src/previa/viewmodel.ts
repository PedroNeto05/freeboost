// AK e luvas padrão recortadas de capturas do próprio jogo (arte da Valve, ver docs/cs2-preview-art.md).
// Cada recorte é uma malha com profundidade medida pela paralaxe entre capturas; o shader faz a mesma projeção do
// jogo, então FOV e offsets movem a arma como um objeto 3D. Camadas:
//   completa (captura 68/-2/2/2): mostra coronha, mão direita e braço que aparecem quando a arma sobe e se afasta;
//   padrao   (captura do padrão do jogo): por cima; na posição padrão a tela é idêntica à captura.
import { Geometry, Mesh, Program, Renderer, Texture } from "ogl";
import completaUrl from "./ak/completa.webp";
import esquerdaUrl from "./ak/esquerda.webp";
import malha from "./ak/malha.json";
import padraoUrl from "./ak/padrao.webp";

interface Pose {
  fov: number;
  x: number;
  y: number;
  z: number;
}
const DEFAULT_POSE: Pose = { fov: 60, x: 1, y: 1, z: -1 };
/** Captura que mostra a arma inteira. */
const FULL_POSE: Pose = { fov: 68, x: -2, y: 2, z: 2 };

/** Imagem parada para quando não há WebGL: a captura padrão, no lugar dela numa tela 1920x1080. */
export const STILL = { url: padraoUrl, x: malha.padrao.x, y: malha.padrao.y, w: malha.padrao.w, h: malha.padrao.h };

/** Pixels (tela de 1080 linhas) por unidade a 1 unidade de distância; o FOV é horizontal numa tela 4:3. */
export const focal = (fov: number) => 720 / Math.tan((fov * Math.PI) / 360);

// As malhas estão em "pixel + profundidade inversa" da captura de origem. P = posição sem nenhum offset.
const vertex = /* glsl */ `
attribute vec2 pixel;
attribute float inverse;
attribute vec2 uv;
uniform vec4 source; // fov, x, y, z da captura
uniform float sourceFocal;
uniform float focalNow;
uniform vec3 offset; // x, y, z atuais
uniform float logicalWidth;
uniform float mirrorGeometry;
uniform float mirrorScreen;
varying vec2 vUv;
varying vec2 vPixel;
varying vec3 vDefault; // o mesmo ponto visto na posição padrão (homogêneo)
void main() {
  float depth = 720.0 / tan(radians(30.0)) / inverse; // Z na captura de origem
  vec2 px = pixel;
  if (mirrorGeometry > 0.5) px.x = 1920.0 - px.x;
  vec3 world = vec3((px.x - 960.0) / sourceFocal * depth, (540.0 - px.y) / sourceFocal * depth, depth);
  vec3 moved = world + vec3(offset.x - source.y, offset.z - source.w, offset.y - source.z);
  vec3 atDefault = world + vec3(1.0 - source.y, -1.0 - source.w, 1.0 - source.z);
  float focalDefault = 720.0 / tan(radians(30.0));
  vDefault = vec3(960.0 * atDefault.z + focalDefault * atDefault.x, 540.0 * atDefault.z - focalDefault * atDefault.y, atDefault.z);
  if (mirrorScreen > 0.5) moved.x = -moved.x;
  vec2 screen = focalNow * moved.xy / moved.z;
  vUv = uv;
  vPixel = pixel;
  gl_Position = vec4(screen.x / (logicalWidth * 0.5), screen.y / 540.0, 0.0, moved.z > 1.0 ? 1.0 : -1.0);
}
`;

const fragment = /* glsl */ `
precision highp float;
uniform sampler2D map;
uniform float feather; // esmaece onde a captura acaba na borda da tela
uniform float pass; // 0: borda espelhada da camada de cima; 1: preenchimento; 2: camada de cima
uniform sampler2D mask; // a captura padrão, para saber o que nela estava escondido atrás da arma
uniform vec4 maskRect;
varying vec2 vUv;
varying vec2 vPixel;
varying vec3 vDefault;
float inside(vec2 p) {
  return min(min(p.x, 1920.0 - p.x), 1080.0 - p.y);
}
float maskAt(vec2 p) {
  vec2 m = (p - maskRect.xy) / maskRect.zw;
  return texture2D(mask, m).a * step(0.0, m.x) * step(m.x, 1.0) * step(0.0, m.y) * step(m.y, 1.0);
}
void main() {
  float screen = inside(vPixel);
  float alpha;
  if (pass < 0.5) {
    alpha = step(screen, 8.0 * feather);
  } else if (pass < 1.5) {
    // Entra no que a captura padrão não fotografou: fora da tela ou atrás da própria arma (nunca no cenário).
    vec2 p = vDefault.xy / vDefault.z;
    float offScreen = 1.0 - smoothstep(mix(-4.0, 8.0, feather), mix(0.0, 20.0, feather), inside(p));
    float hidden = min(maskAt(p), min(
      min(maskAt(p + vec2(4.0, 0.0)), maskAt(p - vec2(4.0, 0.0))),
      min(maskAt(p + vec2(0.0, 4.0)), maskAt(p - vec2(0.0, 4.0)))));
    alpha = max(offScreen, hidden);
  } else {
    alpha = mix(step(0.0, screen), smoothstep(0.0, 8.0, screen), feather);
  }
  gl_FragColor = texture2D(map, vUv) * alpha;
}
`;
type LayerName = keyof typeof malha;
const URLS: Record<LayerName, string> = { padrao: padraoUrl, esquerda: esquerdaUrl, completa: completaUrl };

interface ViewmodelValues extends Pose {
  left: boolean;
}

const smoothstep = (a: number, b: number, t: number) => {
  const k = Math.min(1, Math.max(0, (t - a) / (b - a)));
  return k * k * (3 - 2 * k);
};
const distance = (a: Pose, b: Pose) => Math.hypot((a.x - b.x) / 4.5, (a.y - b.y) / 4, (a.z - b.z) / 4);
export function createViewmodel(canvas: HTMLCanvasElement) {
  const renderer = new Renderer({ canvas, alpha: true, premultipliedAlpha: true, antialias: false, depth: false });
  const { gl } = renderer;
  gl.clearColor(0, 0, 0, 0);

  let values: ViewmodelValues = { ...DEFAULT_POSE, left: false };
  let logicalWidth = 1920;
  let frame = 0;
  let disposed = false;

  function layer(name: LayerName, source: Pose) {
    const data = malha[name];
    const depth = new Uint16Array(Uint8Array.from(atob(data.depth), (c) => c.charCodeAt(0)).buffer);
    const count = (data.cols + 1) * (data.rows + 1);
    const pixel = new Float32Array(count * 2);
    const uv = new Float32Array(count * 2);
    const inverse = new Float32Array(count);
    for (let j = 0, k = 0; j <= data.rows; j++)
      for (let i = 0; i <= data.cols; i++, k++) {
        const x = Math.min(data.w, i * 16);
        const y = Math.min(data.h, j * 16);
        pixel.set([data.x + x, data.y + y], k * 2);
        uv.set([x / data.w, y / data.h], k * 2);
        inverse[k] = depth[k] / 100;
      }
    // Pintor: triângulos mais distantes primeiro (os offsets não mudam a ordem de forma visível).
    const triangles: number[][] = [];
    for (let j = 0; j < data.rows; j++)
      for (let i = 0; i < data.cols; i++) {
        const a = j * (data.cols + 1) + i;
        const b = a + data.cols + 1;
        triangles.push([a, b, a + 1], [a + 1, b, b + 1]);
      }
    const near = (t: number[]) => inverse[t[0]] + inverse[t[1]] + inverse[t[2]];
    triangles.sort((a, b) => near(a) - near(b));

    const geometry = new Geometry(gl, {
      pixel: { size: 2, data: pixel },
      uv: { size: 2, data: uv },
      inverse: { size: 1, data: inverse },
      index: { data: new Uint16Array(triangles.flat()) },
    });
    const texture = new Texture(gl, { generateMipmaps: false, premultiplyAlpha: true, flipY: false });
    const program = new Program(gl, {
      vertex,
      fragment,
      transparent: true,
      cullFace: false,
      depthTest: false,
      uniforms: {
        map: { value: texture },
        source: { value: [source.fov, source.x, source.y, source.z] },
        sourceFocal: { value: focal(source.fov) },
        focalNow: { value: focal(60) },
        offset: { value: [1, 1, -1] },
        logicalWidth: { value: 1920 },
        mirrorGeometry: { value: name === "esquerda" ? 1 : 0 },
        mirrorScreen: { value: 0 },
        feather: { value: 0 },
        pass: { value: 2 },
        mask: { value: texture },
        maskRect: { value: [0, 0, 1, 1] },
      },
    });
    program.setBlendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
    const image = new Image();
    image.addEventListener("load", () => {
      texture.image = image;
      request();
    });
    image.src = URLS[name];
    return { mesh: new Mesh(gl, { geometry, program }), geometry, program, texture, image };
  }

  const layers = {
    completa: layer("completa", FULL_POSE),
    padrao: layer("padrao", DEFAULT_POSE),
    esquerda: layer("esquerda", DEFAULT_POSE),
  };

  const { x, y, w, h } = malha.padrao;
  layers.completa.program.uniforms.mask.value = layers.padrao.texture;
  layers.completa.program.uniforms.maskRect.value = [x, y, w, h];

  function draw() {
    frame = 0;
    if (disposed) return;
    // 0 na posição padrão: ali a tela é a própria captura.
    const moved = smoothstep(0, 0.12, distance(values, DEFAULT_POSE));
    gl.clear(gl.COLOR_BUFFER_BIT);
    const top = values.left ? "esquerda" : "padrao";
    // De trás para a frente: borda espelhada, preenchimento com pixels de verdade, captura padrão.
    for (const [name, pass] of [
      [top, 0],
      ["completa", 1],
      [top, 2],
    ] as const) {
      const { program, mesh, texture } = layers[name];
      const u = program.uniforms;
      u.pass.value = pass;
      u.focalNow.value = focal(values.fov);
      u.offset.value = [values.x, values.y, values.z];
      u.logicalWidth.value = logicalWidth;
      u.mirrorScreen.value = values.left ? 1 : 0;
      u.feather.value = moved;
      if (texture.image) renderer.render({ scene: mesh, clear: false });
    }
  }
  // Só desenha quando algo muda; várias mudanças no mesmo quadro viram um desenho.
  const request = () => {
    if (!frame && !document.hidden && !disposed) frame = requestAnimationFrame(draw);
  };
  document.addEventListener("visibilitychange", request);

  return {
    update(next: ViewmodelValues) {
      // mudar a mira ou o radar não redesenha a arma
      if ((Object.keys(next) as (keyof ViewmodelValues)[]).every((key) => next[key] === values[key])) return;
      values = next;
      request();
    },
    resize(width: number, height: number) {
      // Hor+: a altura manda; em 4:3 a tela só fica mais estreita.
      logicalWidth = (1080 * width) / height;
      renderer.dpr = window.devicePixelRatio;
      renderer.setSize(width, height);
      canvas.style.width = "";
      canvas.style.height = "";
      request();
    },
    dispose() {
      disposed = true;
      cancelAnimationFrame(frame);
      document.removeEventListener("visibilitychange", request);
      for (const l of Object.values(layers)) {
        l.image.src = "";
        l.geometry.remove();
        l.program.remove();
        gl.deleteTexture(l.texture.texture);
      }
      // Solta o contexto na hora, sem esperar o coletor de lixo: o canvas é descartado junto.
      gl.getExtension("WEBGL_lose_context")?.loseContext();
    },
  };
}
