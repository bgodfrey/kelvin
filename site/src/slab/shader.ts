export const VERT = `#version 300 es
in vec2 aPos;
out vec2 vUv;
void main() {
  vUv = aPos * 0.5 + 0.5;
  gl_Position = vec4(aPos, 0.0, 1.0);
}`;

export const FRAG = `#version 300 es
precision highp float;
uniform sampler2D uMask;
uniform sampler2D uShade;
uniform sampler2D uSdf;
uniform sampler2D uTim;
uniform sampler2D uNx;
uniform sampler2D uNy;
uniform sampler2D uNoise;
uniform vec4 uScreen;
uniform vec2 uTexSize;
uniform vec2 uTimSize;
uniform vec4 uCrop;
uniform float uTime;
uniform float uCool;
uniform float uDone[16];
uniform float uHold[16];
uniform float uPulse[16];
uniform vec3 uPtr;
uniform vec4 uRail;
uniform float uClock;
uniform float uPx;
uniform float uPageY;
uniform float uView;
uniform vec4 uFlags;
in vec2 vUv;
out vec4 o;

const vec2 GLOW_DIRS[8] = vec2[8](
  vec2(1.0, 0.0),
  vec2(0.70710678, 0.70710678),
  vec2(0.0, 1.0),
  vec2(-0.70710678, 0.70710678),
  vec2(-1.0, 0.0),
  vec2(-0.70710678, -0.70710678),
  vec2(0.0, -1.0),
  vec2(0.70710678, -0.70710678)
);

float hash(vec2 p) {
  p = fract(p * vec2(123.34, 456.21));
  p += dot(p, p + 45.32);
  return fract(p.x * p.y);
}
float vnoise(vec2 p) {
  return texture(uNoise, p * (1.0 / 32.0)).b;
}
float fbm(vec2 p) {
  return texture(uNoise, p * (1.0 / 16.0)).g;
}

vec2 timAt(ivec2 p) {
  p = clamp(p, ivec2(0), ivec2(uTimSize) - 1);
  vec3 t = texelFetch(uTim, p, 0).rgb;
  float u = floor(t.r * 255.0 + 0.5) * 256.0 + floor(t.g * 255.0 + 0.5);
  return vec2(u >= 65534.5 ? 1e6 : u / 65535.0 * 60.0, floor(t.b * 255.0 + 0.5));
}

vec3 heatColor(float h) {
  vec3 c = vec3(0.80, 0.46, 0.29);
  c = mix(c, vec3(0.80, 0.26, 0.08), smoothstep(0.04, 0.22, h));
  c = mix(c, vec3(0.90, 0.31, 0.04), smoothstep(0.20, 0.42, h));
  c = mix(c, vec3(1.00, 0.53, 0.09), smoothstep(0.38, 0.62, h));
  c = mix(c, vec3(1.00, 0.80, 0.34), smoothstep(0.58, 0.82, h));
  c = mix(c, vec3(1.00, 0.97, 0.84), smoothstep(0.80, 1.00, h));
  return c;
}

float heatOf(vec2 tm) {
  float a = tm.x;
  bool rail = tm.y > 199.5;
  bool steel = tm.y > 99.5 && !rail;
  if (steel) return 0.0;
  int g = rail ? 0 : int(tm.y);
  float age = (rail ? uRail.y : uTime) - a;
  if (age < 0.0) return 0.0;
  float h = 0.0;
  if (rail) {
    if (uFlags.y > 0.5) {
      float back = uRail.x - a;
      if (back >= 0.0 && back < uRail.z * 8.0) h = uRail.w * exp(-back / uRail.z);
    }
  } else if (a > 0.0005 && uFlags.x > 0.5) {
    float cool = smoothstep(uDone[g], uDone[g] + 1.05, uTime);
    if (cool < 0.999) {
      float run = age < 4.5 ? exp(-age / 0.31) : 0.0;
      float hold = uHold[g];
      h = max(run, hold) * (1.0 - cool) * (1.0 - uCool);
    }
  }
  if (!rail && a > 0.0005 && uFlags.x > 0.5) {
    float p = uPulse[g];
    if (p > a && p - a < 1.8) h = max(h, exp(-(p - a) / 0.20) * smoothstep(0.0, 0.05, p - a));
  }
  return h;
}

float presentOf(vec2 tm) {
  if (tm.x > 1e5) return 0.0;
  if (tm.x < 0.0005) return 1.0;
  return smoothstep(0.0, 0.035, (tm.y > 199.5 ? uRail.y : uTime) - tm.x);
}

float glowHeat(vec2 uv) {
  vec2 r = vec2(14.0) / uTexSize;
  float s = 0.0;
  for (int i = 0; i < 8; i++) {
    vec2 q = uv + GLOW_DIRS[i] * r;
    vec2 tm = timAt(ivec2(floor(q * uTimSize)));
    s += heatOf(tm) * presentOf(tm);
  }
  return s * 0.125;
}

float studio(vec3 r, vec2 at) {
  vec2 q = r.xy + at;
  float sky = smoothstep(-0.9, 0.85, dot(q, vec2(-0.34, -0.94)));
  float s = dot(q, vec2(0.80, 0.60));
  float key = exp(-pow(abs(s + 0.23) * 5.7, 2.0));
  float flag = exp(-pow(abs(s - 0.11) * 6.0, 2.0));
  float strip = exp(-pow(abs(s - 0.38) * 16.0, 2.0));
  float rim = smoothstep(0.56, 0.97, dot(r.xy, vec2(-0.55, -0.83)));
  return 0.39 + 0.21 * sky + 0.26 * key + 0.16 * strip - 0.16 * flag + 0.42 * rim;
}

void main() {
  vec2 uv = vec2(vUv.x, 1.0 - vUv.y) * uCrop.xy + uCrop.zw;
  vec2 px = uv * uTexSize + vec2(0.0, uPageY);
  float lod = uFlags.w;
  float mask = textureLod(uMask, uv, lod).r;
  float shade = textureLod(uShade, uv, lod).r * 1.6;

  float grain = (hash(px * 0.71 + 3.1) - 0.5) * 0.012
              + (fbm(px * 0.035) - 0.5) * 0.016
              + (fbm(px * 0.004 + 9.0) - 0.5) * 0.012;
  vec3 ceramic = vec3(0.965, 0.965, 0.961) * shade + grain * 0.72;
  ceramic = mix(ceramic, ceramic * vec3(0.985, 0.992, 1.0), clamp(1.0 - shade, 0.0, 1.0));

  bool anyHeat = uFlags.x > 0.5 || uFlags.y > 0.5;
  vec3 col = ceramic;

  if (mask > 0.001 || anyHeat) {
    float sd = (textureLod(uSdf, uv, lod).r * 255.0 - 192.0) * 0.5;
    float dOut = max(0.0, -sd);
    bool maybeGlow = anyHeat && dOut < 88.0;

    if (mask > 0.001 || maybeGlow) {
      vec2 tp = uv * uTimSize - 0.5;
      ivec2 ti = ivec2(floor(tp));
      vec2 tf = fract(tp);
      vec2 t00 = timAt(ti), t10 = timAt(ti + ivec2(1, 0)), t01 = timAt(ti + ivec2(0, 1)), t11 = timAt(ti + ivec2(1, 1));
      vec2 tn = tf.x < 0.5 ? (tf.y < 0.5 ? t00 : t01) : (tf.y < 0.5 ? t10 : t11);
      float mx = max(max(t00.x, t10.x), max(t01.x, t11.x));
      float mn = min(min(t00.x, t10.x), min(t01.x, t11.x));
      float arr = (mx < 1e5 && mx - mn < 0.25) ? mix(mix(t00.x, t10.x, tf.x), mix(t01.x, t11.x, tf.x), tf.y) : tn.x;
      vec2 tm = vec2(arr, tn.y);

      float age = (tn.y > 199.5 ? uRail.y : uTime) - arr;
      float present = arr > 1e5 ? 0.0 : (arr < 0.0005 ? 1.0 : smoothstep(0.0, 0.035, age));
      float heat = anyHeat ? heatOf(tm) : 0.0;

      if (maybeGlow) {
        float nearHot = heat * present;
        if (dOut > 0.0) nearHot = mix(nearHot, glowHeat(uv), smoothstep(0.0, 6.0, dOut));
        if (nearHot > 0.002) {
          float win = clamp(1.0 - dOut / 88.0, 0.0, 1.0);
          float glow = pow(nearHot, 1.3) * exp(-dOut / (5.0 + 15.0 * nearHot)) * win;
          float wide = pow(nearHot, 2.4) * exp(-dOut / 34.0) * win * 0.13;
          ceramic += vec3(1.0, 0.42, 0.10) * glow * 0.70 * (0.35 + 0.65 * shade) + vec3(1.0, 0.56, 0.24) * wide;
        }
      }

      col = ceramic;
      float cov = mask * present;
      if (cov > 0.001) {
        if (tn.y > 99.5 && tn.y < 199.5) {
          vec3 steel = vec3(0.846, 0.842, 0.836) * (0.93 + 0.07 * smoothstep(0.0, 3.0, sd)) + grain;
          col = mix(ceramic, steel, cov);
        } else {
          vec2 sp = vec2(vUv.x, 1.0 - vUv.y) * uScreen.xy + uScreen.zw;
          float inner = clamp(sd / 3.0, 0.0, 1.0);
          float core = smoothstep(0.0, 16.0, sd);
          float mol = smoothstep(0.12, 0.55, heat);
          vec2 nb = vec2(textureLod(uNx, uv, lod).r, textureLod(uNy, uv, lod).r) * 2.0 - 1.0;
          vec2 fl = vec2(-uClock * 0.30, uClock * 0.07);
          vec2 rip = vec2(vnoise(px * 0.007 + fl) - 0.5, vnoise(px * 0.007 + 31.7 - fl.yx) - 0.5);
          vec2 fine = vec2(vnoise(px * 0.11) - 0.5, vnoise(px * 0.11 + 13.1) - 0.5);
          vec2 nxy = nb * (0.72 + 0.28 * mol) + rip * (0.03 + 0.20 * mol) * core + fine * 0.018;
          float nl = dot(nxy, nxy);
          if (nl > 0.94) nxy *= sqrt(0.94 / nl);
          vec3 N = vec3(nxy, sqrt(1.0 - dot(nxy, nxy)));
          vec3 R = reflect(vec3(0.0, 0.0, -1.0), N);
          vec2 shift = vec2(0.0, clamp(sp.y - 0.5, -1.0, 1.0) * 0.16) + (uPtr.xy - uv) * vec2(1.0, uTexSize.y / uTexSize.x) * 0.18 * uPtr.z;
          float scratch = (hash(vec2(floor(px.y * 1.3), 7.0)) - 0.5) * 0.045 + (vnoise(vec2(px.x * 0.02, px.y * 0.9)) - 0.5) * 0.045;
          vec2 at = (sp - 0.5) * vec2(1.1, 1.1 * uView) + vec2(shift.x, shift.y * 2.2 + scratch);
          float rough = (vnoise(vec2(px.x * 0.007, px.y * 0.82)) - 0.5)
                      + 0.35 * (vnoise(vec2(px.x * 0.03, px.y * 0.47)) - 0.5);
          float env = studio(R, at + vec2(0.0, rough * 0.06));
          float wallOcc = mix(clamp(0.50 + 0.55 * shade, 0.72, 1.12), 1.0, smoothstep(0.0, 3.6, sd));
          float lit = env + rough * (0.08 + 0.04 * core) + (hash(floor(px)) - 0.5) * 0.018;
          vec3 cold = mix(vec3(0.34, 0.14, 0.08), vec3(0.60, 0.29, 0.17), smoothstep(0.12, 0.30, lit));
          cold = mix(cold, vec3(0.79, 0.43, 0.26), smoothstep(0.28, 0.48, lit));
          cold = mix(cold, vec3(0.95, 0.65, 0.48), smoothstep(0.48, 0.70, lit));
          cold = mix(cold, vec3(1.0, 0.82, 0.68), smoothstep(0.70, 0.92, lit));
          cold = mix(cold, vec3(1.0, 0.93, 0.86), smoothstep(0.92, 1.25, lit));
          float fresnel = pow(1.0 - N.z, 3.0);
          cold = mix(cold, vec3(1.0, 0.88, 0.73), fresnel * 0.72) * wallOcc;

          vec3 copper = cold;
          if (heat > 0.02) {
            float flow = fbm(px * 0.009 + vec2(-uClock * 0.35, uClock * 0.08));
            float edgeCool = (1.0 - inner) * 0.16 + (1.0 - core) * 0.07;
            float h2 = clamp(heat + (flow - 0.5) * 0.10 * mol - edgeCool * smoothstep(0.05, 0.5, heat) * (1.0 - smoothstep(0.85, 1.0, heat)), 0.0, 1.0);
            vec3 hot = heatColor(h2) * (0.80 + 0.30 * N.z);
            hot += vec3(1.0, 0.90, 0.70) * max(env - 0.85, 0.0) * (0.22 + 0.16 * mol) + vec3(0.9, 0.5, 0.2) * (env - 0.6) * 0.10;
            float streak = smoothstep(0.52, 0.80, fbm(vec2(px.x * 0.0045 - uClock * 0.22, px.y * 0.028 + 3.0)));
            hot += vec3(1.0, 0.78, 0.46) * streak * 0.14 * mol * inner;
            hot *= mix(0.78, 1.0, smoothstep(0.0, 2.6, sd));
            float hotMix = smoothstep(0.07, 0.48, heat);
            copper = mix(cold, hot, hotMix);
            copper += vec3(1.0, 0.9, 0.7) * pow(heat, 3.0) * 0.30;
          }
          col = mix(ceramic, copper, cov);
        }
      }
    }
  }
  o = vec4(clamp(col, 0.0, 1.0), 1.0);
}`;
