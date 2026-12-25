import { program } from '../../src/webgl';
import { mesh, materials } from './mesh';
import { surface } from './surface';

const vertex = `#version 300 es
layout(location=0) in vec3 pos;
layout(location=1) in vec3 normal;
layout(location=2) in float material;
out vec3 p;
flat out vec3 n;
flat out int mat;
void main(){
  p = pos - vec3(28.,13.,0.);
  n = normalize(normal);
  mat = int(material);
  gl_Position=vec4(p.x/30.,-p.y/15.,-p.z/64.,1.);
}`;

const fragment = `#version 300 es
precision highp float;
uniform sampler2D artwork;
in vec3 p;
flat in vec3 n;
flat in int mat;
out vec4 color;

float grain(vec2 uv) {
  vec3 a=fract(uv.xyx*vec3(.1031,.11369,.13787));
  a+=dot(a,a.yzx+19.19);
  return fract((a.x+a.y)*a.z)-.5;
}
float strip(float d,float w, float blur) {
  return 1.-smoothstep(w,w+blur,abs(d));
}
void main() {
  vec3 v=vec3(0.,0.,1.);
  vec3 r=reflect(-v,n);
  float f=pow(1.-clamp(dot(n,v),0.,1.),4.);
  float lambert=max(0.,dot(n,normalize(vec3(-.44,-.35,.85))));
  float noise=grain(p.xy*153.+p.zz*36.);
  float diffuse=.48+.59*lambert+.1*n.z;
  float k=dot(p.xy,vec2(.033,.012)) + .76*r.x + .12*r.z;
  float key=strip(k+.52,.14,.52);
  float rim=strip(k-.81,.17,.28);
  float band=strip(k-.16,.052,.045);
  float bounce=strip(r.y+r.z*.76+p.y*.009,.13,.31);
  float glide=strip(k-1.83,.045,.31);
  vec3 light=vec3(1.,.963,.91)*key + vec3(.83,.92,1.)*rim;
  vec3 albedo;
  if(mat==${materials.mask}||mat==${materials.chip}) {
    vec2 uv=p.xy/vec2(56.,26.)+.5;
    vec4 ink=texture(artwork, uv);
    if (ink.a < .46) discard;
    vec3 coat=mat==${materials.mask}?vec3(.049,.058,.072):vec3(.073);
    albedo=ink.rgb*(.77+.13*n.z) + coat*(light+.16*bounce+1.13*glide) + f*.18 + noise*.037;
    if (mat==${materials.mask}) {
      vec2 d=(p.xy-vec2(25.16,-6.65))*vec2(1.,1.5);
      albedo+=vec3(.62,.16,.02)*exp(-dot(d,d)*.76);
    }
  } else if (mat==${materials.edge}) {
    float layer=strip(p.z+1.3,.026,.02)+strip(p.z+.24,.035,.02);
    albedo=(vec3(.255,.216,.16)+vec3(.33,.21,.085)*layer)*(.62+.36*lambert+.27*key)+noise*.048;
    if (p.z>-.1) albedo=vec3(.12)+light*.17;
  } else if(mat==${materials.gold}||mat==${materials.silver}||mat==${materials.foil}) {
    vec3 tint=mat==${materials.gold}?vec3(1.,.754,.388):vec3(.961,.98,1.);
    float foil=grain(vec2(p.y*103.,floor(p.x*1.3)));
    float intensity=.232+.175*n.z+.125*lambert+.17*f+.145*bounce;
    intensity+=.155*sin(1.7*p.y+n.x*3.+.27*p.x+n.z);
    intensity+=.13*sin(3.2*dot(r,vec3(.32,.67,.42))+p.x*.47);
    if(mat==${materials.gold})intensity+=.12;
    albedo = tint*(intensity + .35*light + .27*glide + .12*band);
    albedo+=noise*.034;
    if(mat==${materials.foil}) {
      albedo += foil*.105;
      albedo -= .15*strip(k+.72,.08,.19);
    }
    if(p.z<0.)albedo*=.52+.31*p.z;
    if(mat==${materials.silver})albedo*=.70+.30*smoothstep(.0, .55, p.z);
    if(mat==${materials.gold} && n.z>.94) {
      albedo*=vec3(1.,.925,.74);
      albedo+=vec3(.27,.29,.31)*strip(k+.87,.022,.17);
    }
  } else if (mat==${materials.amber}) {
    vec2 d=(p.xy-vec2(25.16,-6.65))*vec2(1.,1.55);
    albedo=vec3(1.,.41,.035)+vec3(0.,.53,.5)*exp(-dot(d,d)*6.);
  } else {
    vec3 tint=mat==${materials.plastic}?vec3(.107,.109,.118):
      mat==${materials.ceramic}?vec3(.506,.392,.293):
      mat==${materials.orange}?vec3(.84,.269,.05):vec3(.037,.035,.039);
    albedo=tint*diffuse + (.08*light+.036*glide)*(.35+.65*lambert) + f*.068 + noise*.036;
    if(mat==${materials.socket}) albedo*=.55;
  }
  color=vec4(albedo,1.);
}`;

export function studio(canvas: HTMLCanvasElement) {
  const gl = canvas.getContext('webgl2', { antialias: true, alpha: true });
  if (!gl) throw new Error('Baking the assembled board requires WebGL2');
  const pipeline = program(gl, vertex, fragment);
  gl.useProgram(pipeline);
  gl.enable(gl.DEPTH_TEST);
  const data = mesh();
  gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
  gl.bufferData(gl.ARRAY_BUFFER, data, gl.STATIC_DRAW);
  for (const i of [0, 1, 2]) {
    gl.enableVertexAttribArray(i);
    gl.vertexAttribPointer(i, i === 2 ? 1 : 3, gl.FLOAT, false, 28, i * 12);
  }
  gl.bindTexture(gl.TEXTURE_2D, gl.createTexture());
  gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, surface('mask'));
  gl.generateMipmap(gl.TEXTURE_2D);
  for (const edge of [gl.TEXTURE_WRAP_S, gl.TEXTURE_WRAP_T]) gl.texParameteri(gl.TEXTURE_2D, edge, gl.CLAMP_TO_EDGE);
  gl.drawArrays(gl.TRIANGLES, 0, data.length / 7);
}
