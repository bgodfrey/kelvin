import { program } from '../webgl';
import { lastLayer, type Pad, type Track } from './board';

const vertex = `#version 300 es
layout(location=0) in vec3 point;
layout(location=1) in vec3 normal;
layout(location=2) in vec4 item;
layout(location=3) in vec2 size;
uniform vec4 camera;
uniform float gap;
uniform bool pad;
out vec3 N;
out vec3 P;
out float depth;

vec3 view(vec3 v) {
  vec2 p = mat2(camera.x,camera.y,-camera.y,camera.x) * v.xy;
  return vec3(p.x, v.z*camera.z - p.y*camera.w, p.y*camera.z + v.z*camera.w);
}

void main() {
  vec2 xy;
  float h;
  vec3 n = normal;
  if (pad) {
    float r = mix(item.w,item.z,point.x);
    xy = item.xy + r * vec2(cos(point.y), sin(point.y));
    depth = mix(size.y,size.x,point.z);
    h = (point.z - 0.5) * 0.72;
  } else {
    vec2 axis = item.zw - item.xy;
    vec2 dir = normalize(axis);
    mat2 basis = mat2(dir,vec2(-dir.y,dir.x));
    xy = mix(item.xy,item.zw,point.x) + basis * vec2((point.x-.5)*.45,point.y)*size.x;
    depth = size.y;
    h = point.z * min(.43, size.x*.44);
    n.xy = basis * normal.xy;
  }
  P = vec3(xy, (${lastLayer}. - 2.*depth)*gap*.5 + h);
  N = view(n);
  vec3 eye = view(P);
  gl_Position = vec4(eye.xy / 73. - vec2(0., -.038), -eye.z / 128., 1.);
}`;

const fragment = `#version 300 es
precision highp float;
in vec3 N;
in vec3 P;
in float depth;
uniform float sweep;
out vec4 color;

float box(float x, float spread) {
  return 1.0-smoothstep(spread*.4,spread,abs(x));
}

void main() {
  vec3 n = normalize(N);
  vec3 r = reflect(vec3(0.,0.,-1.), n);
  float x = r.x + .012*P.x + .006*P.y;
  float y = r.y + .006*P.x;
  float strip = box(x+.45*y+.33, .22) + box(x-.7, .19) + .5*box(x+.97,.13);
  float sky = clamp(.45 + .53*n.y - .22*n.x + .08*n.z,0.,1.);
  float light = .65*sky + .24*r.y + .13 + .10*sin(7.*x+2.*y);
  vec3 copper = mix(vec3(.46,.145,.057),vec3(1.,.58,.32),clamp(light,0.,1.));
  float glint = strip*.64 + .48*box(y-.87,.23) + .26*pow(1.-abs(n.z),3.);
  copper = mix(copper,vec3(1.,.958,.91),clamp(glint,0.,.96));
  float inner = smoothstep(.0,2.,depth) * (1.-smoothstep(18.,50.,max(abs(P.x),abs(P.y))));
  copper *= 1.-.23*inner;
  float band = box(P.x*.8+P.y*.48-1.7*depth-sweep,9.);
  color = vec4(mix(copper,vec3(1.,.84,.6),.38*band),1.);
}`;

function mesh(round: boolean) {
  const vertices: number[] = [];
  const indices: number[] = [];
  const sections = round ? 16 : 1;
  const profile = round
    ? [[0,0,-1,0],[0,.84,-1,0],[.13,1,-.38,.92],[.87,1,.38,.92],[1,.84,1,0],[1,0,1,0]]
    : [[-.5,-1,-1,0],[-.5,.35,-1,0],[-.32,1,-.24,.97],[.32,1,.24,.97],[.5,.35,1,0],[.5,-1,1,0]];
  for (let i = 0; i <= sections; i++) {
    const a = 2 * Math.PI * i / sections;
    profile.forEach(([r, z, u, v], j) => {
      const n = vertices.length / 6;
      if (round) vertices.push(r, a, z, u*Math.cos(a), u*Math.sin(a), v);
      else vertices.push(i, r, z, 0, u, v);
      if (i && j) {
        const m = n - profile.length;
        indices.push(m - 1, n - 1, n, m - 1, n, m);
      }
    });
  }
  return { vertices, indices };
}

export function metal(gl: WebGL2RenderingContext, tracks: Track[], pads: Pad[]) {
  const shader = program(gl, vertex, fragment);
  gl.useProgram(shader);
  gl.enable(gl.DEPTH_TEST);
  const camera = gl.getUniformLocation(shader, 'camera');
  const spacing = gl.getUniformLocation(shader, 'gap');
  const sweep = gl.getUniformLocation(shader, 'sweep');
  const pad = gl.getUniformLocation(shader, 'pad');
  const batch = (round: boolean, items: Track[] | Pad[]) => {
    const vao = gl.createVertexArray();
    gl.bindVertexArray(vao);
    const { vertices, indices } = mesh(round);
    function upload(data: number[], index: number, split: number) {
      gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
      gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(data), gl.STATIC_DRAW);
      for (const n of [index, index + 1]) {
        gl.enableVertexAttribArray(n);
        gl.vertexAttribPointer(n, n === index ? split : 6 - split, gl.FLOAT, false, 24, n === index ? 0 : 4 * split);
        if (index) gl.vertexAttribDivisor(n, 1);
      }
    }
    upload(vertices, 0, 3);
    upload(items.flat(), 2, 4);
    gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, gl.createBuffer());
    gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, new Uint16Array(indices), gl.STATIC_DRAW);
    return () => {
      gl.bindVertexArray(vao);
      gl.uniform1i(pad, +round);
      gl.drawElementsInstanced(gl.TRIANGLES, indices.length, gl.UNSIGNED_SHORT, 0, items.length);
    };
  };
  const traces = batch(false, tracks);
  const terminals = batch(true, pads);
  return (yaw: number, pitch: number, gap: number, progress: number) => {
    gl.viewport(0, 0, gl.drawingBufferWidth, gl.drawingBufferHeight);
    gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
    gl.uniform4f(camera, Math.cos(yaw), Math.sin(yaw), Math.cos(pitch), Math.sin(pitch));
    gl.uniform1f(spacing, gap);
    gl.uniform1f(sweep, progress * 174 - 96);
    traces();
    terminals();
  };
}
