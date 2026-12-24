#version 330
// The liquid: one body made of the orb and the drop under its cursor.
// Positions and sizes are window pixels, y down.
out vec4 color;
uniform vec2 screen, orb, drop, speed;
uniform float time, wobble, level, px, orb_r, drop_r;
uniform vec3 mid, light, deep;

float hash(vec2 p) { return fract(sin(dot(p, vec2(127.1, 311.7))) * 43758.5453); }
float noise(vec2 p) {
    vec2 i = floor(p), f = fract(p);
    f = f * f * (3. - 2. * f);
    return mix(mix(hash(i), hash(i + vec2(1, 0)), f.x), mix(hash(i + vec2(0, 1)), hash(i + vec2(1, 1)), f.x), f.y);
}
float cloud(vec2 p) {
    float s = 0., a = .5;
    for (int i = 0; i < 2; i++) {
        s += a * noise(p);
        p = mat2(1.2, .9, -.9, 1.2) * p;
        a *= .5;
    }
    return s;
}
float join(float a, float b, float k) {
    float x = max(k - abs(a - b), 0.) / k;
    return min(a, b) - x * x * k * .25;
}
float body(vec2 p) {
    vec2 e = p - orb;
    float v = length(speed);
    if (v > .001) { // stretch along the way it moves
        vec2 u = speed / v;
        float s = 1. + min(v * .012, .35), al = dot(e, u);
        e = e - u * al + u * al / s;
        e += (e - u * dot(e, u)) * (s - 1.);
    }
    float l = length(e);
    vec2 u = e / max(l, .001);
    float w = noise(u * 1.7 + time * .9) - .5 + (noise(u * 3.5 - time * 1.6) - .5) * (.35 + level * 1.6);
    return join(l - orb_r * (1. + w * (wobble + level * .16) * 2. + level * .12), length(p - drop) - drop_r, orb_r * .95);
}
void main() {
    vec2 p = vec2(gl_FragCoord.x, screen.y - gl_FragCoord.y);
    float d = body(p);
    if (d > orb_r * 2.6) {
        color = vec4(0);
        return;
    }
    vec2 c = distance(p, orb) < distance(p, drop) + orb_r * .4 ? orb : drop;
    vec2 e = p - c, v = e / max(length(e) - d, 1.);
    float z = sqrt(clamp(1. - dot(v, v), 0., 1.));
    vec3 n = vec3(v, z);
    vec2 u = v * (.75 + .25 * z);
    vec2 m = vec2(cloud(u * .75 + time * .3), cloud(u * .75 + 9. - time * .26)) - .37;
    float f = cloud(u * .8 + m * 2.6 + vec2(time * .12, -time * .2)), g = cloud(u * .9 - m * 2.2 + 4. + time * .16);
    vec3 col = mix(deep, mid, smoothstep(.12, .5, f + z * .06));
    col = mix(col, light, smoothstep(.36, .72, g) * .8);
    float rim = pow(1. - z, 2.2);
    col += light * rim * .55 + mid * rim * .35;
    col += pow(max(dot(n, normalize(normalize(vec3(-.5, -.75, .7)) + vec3(0, 0, 1))), 0.), 70.) * .6;
    col += light * pow(max(dot(n, normalize(vec3(.55, .8, .35))), 0.), 5.) * .28;
    col *= .72 + .4 * z;
    float glow = exp(-max(d, 0.) / (orb_r * (.34 + level * .5))) * (.34 + level * .45);
    float shade = exp(-max(d - orb_r * .05, 0.) / (orb_r * .5)) * .32;
    color = mix(vec4(mid * glow, glow * .55 + shade * (1. - glow)), vec4(col, 1.), smoothstep(px, -px, d));
}
