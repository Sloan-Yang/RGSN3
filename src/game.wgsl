struct Camera {
    view_projection: mat4x4<f32>,
    eye: vec4<f32>,
    daylight: vec4<f32>,
    fog: vec4<f32>,
    key: vec4<f32>,
    emitters: array<vec4<f32>, 4>,
    radiance: array<vec4<f32>, 4>,
    contact: vec4<f32>,
    contact_axis: vec4<f32>,
}
struct Material {
    color: vec4<f32>,
    params: vec4<f32>,
    tint: vec4<f32>,
    outer_tint: vec4<f32>,
    rect: vec4<f32>,
    layer: u32,
    origin: u32,
    marks: u32,
    player_detail: u32,
}
struct Stamp {
    rest: vec3<f32>,
    wet: f32,
    radius: f32,
    lean: f32,
    run: f32,
    side: f32,
}

@group(0) @binding(0) var<uniform> camera: Camera;
@group(1) @binding(0) var<storage, read> joints: array<mat4x4<f32>>;
@group(1) @binding(1) var<storage, read> stamps: array<Stamp>;
@group(2) @binding(0) var albedo: texture_2d<f32>;
@group(2) @binding(1) var pixel_filter: sampler;
@group(2) @binding(2) var<uniform> material: Material;
@group(2) @binding(3) var detail_mask: texture_2d<f32>;
@group(2) @binding(4) var<storage, read> overlay_uv: array<vec2<f32>>;

struct Vertex {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) bone: vec4<u32>,
    @location(4) weight: vec4<f32>,
}
struct Fragment {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) world: vec3<f32>,
    @location(3) detail: vec2<f32>,
    @location(4) rest: vec3<f32>,
}

@vertex fn vertex(v: Vertex, @builtin(vertex_index) index: u32) -> Fragment {
    let skin = joints[v.bone.x] * v.weight.x + joints[v.bone.y] * v.weight.y
             + joints[v.bone.z] * v.weight.z + joints[v.bone.w] * v.weight.w;
    let pos = skin * vec4(v.position, 1.);
    var o: Fragment;
    o.clip = camera.view_projection * pos;
    o.world = pos.xyz;
    o.normal = (skin * vec4(v.normal, 0.)).xyz;
    o.uv = v.uv;
    o.rest = v.position;
    o.detail = vec2(0.);
    if (material.layer != 0u) { o.detail = overlay_uv[index - material.origin]; }
    return o;
}


// Change albedo only; coverage, depth, cutouts, and wet highlights are still
// those of the underlying skin. The local coordinates travel with its pose.
fn pigment(skin: vec3<f32>, coord: vec2<f32>) -> vec3<f32> {
    if (material.layer == 1u) {
        let offset = coord / material.tint.w;
        let mask = textureSample(detail_mask, pixel_filter, vec2(0.5) + offset);
        let radius = length(offset);
        let center = 1. - smoothstep(0.018, 0.050, radius);
        let shade = 0.78 + 0.30 * dot(mask.rgb, vec3(0.30, 0.59, 0.11)) - 0.10 * center;
        let opacity = max(mask.a, center) * (1. - smoothstep(0.15, 0.19, radius));
        return mix(skin, material.tint.rgb * shade, opacity);
    }
    if (material.layer == 2u && material.tint.w > 0.) {
        let uv = material.rect.xy + coord * material.rect.zw;
        let hair = textureSample(detail_mask, pixel_filter, uv).a;
        let edge = 1. - smoothstep(0.43, 0.50, max(abs(coord.x), abs(coord.y)));
        let coverage = hair * edge * material.tint.w;
        return mix(skin, material.tint.rgb, coverage * (2. - coverage));
    }
    if (material.layer == 3u) {
        // Only the neutral TN/KN insert carries these coordinates. Preserve
        // texture shading and taper both colors to unmodified skin at its rim.
        let coverage = 1. - smoothstep(0.74, 1., length(coord));
        let inner = 1. - smoothstep(0.66, 1., length(coord * vec2(2.35, 1.05)));
        let tint = mix(material.outer_tint.rgb, material.tint.rgb, inner);
        return skin * mix(vec3(1.), tint, coverage);
    }
    return skin;
}

fn dab(delta: vec2<f32>, radius: vec2<f32>) -> f32 {
    let p = delta / radius;
    return 1. - smoothstep(0.25, 1., dot(p, p));
}

// Use the continuous S15 atlas across its rigid links. The neutral A01
// inserts have incompatible UVs, so project in bind space before skinning.
// Channels: blood, clear residue, exterior residue.
fn stains(v: Fragment) -> vec3<f32> {
    if (material.player_detail != 0u) {
        let uv = v.uv;
        return vec3(
            max(dab(uv - vec2(0.296, 0.254), vec2(0.061, 0.105)),
                dab(uv - vec2(0.373, 0.313), vec2(0.047, 0.026))),
            dab(uv - vec2(0.262, 0.217), vec2(0.042, 0.061)),
            dab(uv - vec2(0.326, 0.182), vec2(0.086, 0.033)));
    }
    let p = v.rest;
    if (p.y < 9.4 || p.y > 12.4 || abs(p.x) > 0.8 || p.z <= 0.1) { return vec3(0.); }
    let groin = p.xy - vec2(0., 10.86);
    let thigh = vec2(abs(p.x), p.y + 0.065 * sign(p.x));
    let inner = thigh - vec2(0.30, 10.32);
    let blood = max(dab(groin, vec2(0.13, 0.24)),
        max(dab(vec2(inner.x + 0.11 * inner.y, inner.y), vec2(0.11, 0.34)),
            dab(inner - vec2(0.045, -0.37), vec2(0.046, 0.066))));
    let fluid = max(dab(groin - vec2(0.051, 0.02), vec2(0.067, 0.19)),
                    dab(groin - vec2(0.024, -0.14), vec2(0.056, 0.068)));
    let outer = thigh - vec2(0.52, 10.10);
    let outside = max(dab(vec2(outer.x - 0.13 * outer.y, outer.y), vec2(0.084, 0.30)),
        max(dab(p.xy - vec2(-0.17, 11.85), vec2(0.124, 0.25)),
            dab(p.xy - vec2(0.046, 11.99), vec2(0.069, 0.12))));
    return vec3(blood, fluid, outside) * smoothstep(0.1, 0.36, p.z);
}

fn marked(albedo_rgb: vec3<f32>, v: Fragment) -> vec3<f32> {
    if ((material.marks & 7u) == 0u) { return albedo_rgb; }
    let coverage = stains(v);
    var rgb = albedo_rgb;
    if ((material.marks & 1u) != 0u) {
        rgb = mix(rgb, vec3(0.58, 0.052, 0.084), 0.83 * coverage.r);
    }
    if ((material.marks & 2u) != 0u) {
        rgb = mix(rgb, vec3(0.94, 0.98, 1.04), 0.52 * coverage.g);
    }
    if ((material.marks & 4u) != 0u) {
        rgb = mix(rgb, vec3(1., 0.985, 0.94), 0.79 * coverage.b);
    }
    return rgb;
}

fn bead(p: vec3<f32>, radii: vec3<f32>) -> f32 {
    let q = p / radii;
    return 1. - smoothstep(0.38, 1., dot(q, q));
}

// The upper bits are populated only for the receiving body. Work in 3D
// across UV seams, before lighting, so posing does not slide the stain.
fn deposited(skin: vec3<f32>, rest: vec3<f32>, count: u32) -> vec3<f32> {
    var rgb = skin;
    for (var i = 0u; i < count; i = i + 1u) {
        let s = stamps[i];
        let d = rest - s.rest;
        if (dot(d, d) > 16. * s.radius * s.radius) { continue; }
        let p = d / s.radius;
        let t = clamp(-p.y, 0., s.run);
        let trail = p - vec3(s.lean * t, -t, 0.);
        let tip = p - vec3(s.lean * s.run, -s.run, 0.);
        let width = mix(0.43, 0.19, t / s.run);
        let streak = max(bead(trail, vec3(width, 0.3, width)),
                         bead(tip, vec3(0.36, 0.47, 0.36)));
        let core = max(bead(p, vec3(0.94, 1.1, 0.94)),
                       bead(p - vec3(0.67 * s.side, 0.26, 0.), vec3(0.57, 0.39, 0.55)));
        let drops = max(bead(p - vec3(-1.32 * s.side, 0.64, 0.), vec3(0.26, 0.32, 0.4)),
                        bead(p - vec3(0., 1.43, 0.24 * s.side), vec3(0.23, 0.25, 0.34)));
        let mask = max(core, max(streak, drops));
        if (mask == 0.) { continue; }
        // Glossy high points recede into a matte translucent film with a
        // more opaque drying edge. The dry coverage never decays to zero.
        let glint = max(bead(p - vec3(-0.23, 0.46, 0.), vec3(0.39, 0.19, 0.56)),
                        bead(tip - vec3(-0.08, 0.1, 0.), vec3(0.16, 0.18, 0.23)));
        let edge = 1. - smoothstep(0.55, 1., mask);
        let dry = mix(rgb, vec3(1., 0.975, 0.91), mask * (0.56 + 0.36 * edge));
        let wet = mix(rgb, vec3(1.06, 1.07, 1.09) + 0.26 * glint, mask * 0.94);
        rgb = mix(dry, wet, s.wet);
    }
    return rgb;
}

// RFX1 uses negative material kinds so stock models and actors keep the
// original light response. The lightmap stores visibility, sun and fixture
// irradiance, not a pre-tinted screenshot; daylight still follows the clock.
fn scenery(v: Fragment, tex: vec3<f32>, base: vec3<f32>, n: vec3<f32>,
           view: vec3<f32>, key: vec3<f32>, finish: u32) -> vec3<f32> {
    let day = camera.daylight.w;
    let angle = clamp(abs(dot(n, view)), 0., 1.);
    let rim = pow(1. - angle, 4.);
    let sky = 0.5 + 0.5*n.y;
    let facing = max(0., dot(n, key));
    let half_dir = normalize(key + view + vec3(0.00001));
    let gloss = max(0., dot(n, half_dir));
    var light = vec3(0.93, 0., 0.);
    if (material.layer == 4u) {
        light = textureSampleLevel(detail_mask, pixel_filter, v.detail, 0.).rgb;
    }
    let visibility = light.r;
    let sun = day * light.g;
    let fixture = (1. - 0.76*day) * light.b;
    let indirect = mix(vec3(0.78,0.75,0.74), vec3(0.99,1.015,1.07), sky);
    let ambient = mix(vec3(0.47,0.49,0.56), vec3(1.), visibility);
    let incident = indirect * ambient * (0.965 + 0.085*facing)
        + vec3(0.40,0.309,0.175)*sun
        + vec3(0.64,0.405,0.195)*fixture;
    var col = base * incident;
    let window = vec3(0.91,0.955,1.) * (0.29 + 0.71*day);
    switch finish {
        case 2u: { // lacquered wood
            col += (0.066*pow(gloss,27.) + 0.103*rim)*window*visibility;
        }
        case 3u: { // warm plaster, cool skylight at the ceiling
            col = col*vec3(1.045,1.033,1.005) + 0.012*visibility;
        }
        case 4u: { // diffuse textile sheen
            col += base*(0.116*rim + 0.036*facing);
        }
        case 5u, 12u: { // stone, glazed ceramics
            let glaze = select(0.061,0.27,finish==12u);
            col += window * visibility * glaze * (pow(gloss,44.)+rim*0.51);
        }
        case 6u, 7u: { // metal and glass
            let reflected = reflect(-view,n);
            let strip = smoothstep(0.31,0.41,reflected.y) * (1.-smoothstep(0.44,0.67,reflected.y));
            col += window * (0.205*rim+0.134*strip+0.39*pow(gloss,79.)) * visibility;
        }
        case 8u, 18u: { // fine foliage is partially backlit
            let through = max(0.,-dot(n,key));
            // Some legacy leaf cards animate to a zero diffuse multiplier;
            // retain their painted skylight rather than a black silhouette.
            let leaves = max(base,tex*vec3(0.67,0.72,0.72));
            col = leaves * (vec3(0.785,0.834,0.814)+0.18*sky+0.075*facing
                + vec3(0.18,0.185,0.096)*through*day);
        }
        case 9u: {
            let p = v.world.xz;
            let time = camera.eye.w;
            let near = 1. - smoothstep(62.,242.,distance(camera.eye.xyz,v.world));
            let chop = sin(dot(p,vec2(0.133,-0.217))+time*0.72);
            let swell = sin(dot(p,vec2(0.32,0.71))+time*1.6+1.5*chop);
            let ripple = sin(dot(p,vec2(-1.7,0.84))+time*2.21+swell);
            let crosswave = sin(dot(p,vec2(1.11,1.49))-time*1.03+chop);
            let wave = normalize(n + near*vec3(0.062*ripple+0.052*chop,0.,0.085*swell+0.061*crosswave));
            let glint = pow(max(0.,dot(wave,half_dir)),138.);
            let fresnel = pow(1.-clamp(abs(dot(wave,view)),0.,1.),3.);
            let water = mix(base*vec3(0.84,1.02,1.04),vec3(0.59,0.813,0.938),0.12+0.34*fresnel);
            col = water + near*(vec3(0.013,0.022,0.026)*(swell+ripple+crosswave)+window*glint*0.36);
        }
        case 10u: {
            let horizon = 1.-smoothstep(0.,0.52,-view.y);
            col = mix(base,vec3(0.922,0.94,0.98),0.46*horizon*day);
        }
        case 16u, 17u: { col = base; } // authored cloud and night layers
        case 11u: { col += vec3(0.28,0.205,0.115)*(1.-0.70*day); }
        case 13u: { // the white studio has no diffuse map
            col = mix(vec3(0.62,0.70,0.805),vec3(0.976,0.953,0.925),sky)*ambient;
        }
        case 14u: { col *= vec3(0.977,1.,0.982); }
        case 15u: { // panoramic apartment glazing
            let dusk = tex*vec3(0.235,0.315,0.53);
            col = mix(dusk,tex*1.035,day) + window*rim*0.125;
        }
        case 19u: { col += 0.071*pow(gloss,30.)*window; }
        default: {}
    }
    return col;
}

@fragment fn fragment(v: Fragment) -> @location(0) vec4<f32> {
    let tex = textureSample(albedo, pixel_filter, v.uv);
    var base = marked(pigment(tex.rgb, v.detail) * material.color.rgb, v);
    let mode = material.params.x;
    let kind = material.params.y;
    let alpha = tex.a * material.color.a;
    if (alpha < 0.035) { discard; }
    if (mode == 3.) { return vec4(tex.rgb * material.color.rgb,alpha); }
    if (mode == 4.) {
        // Streams: use the animated normals for a cool edge and bright core.
        // Preserve the source texture, XA opacity and normal scene depth test.
        let facing = abs(dot(normalize(v.normal + vec3(0.000001)), normalize(camera.eye.xyz - v.world)));
        let tint = mix(vec3(0.60, 0.72, 0.88), vec3(1.13, 1.17, 1.21), smoothstep(0.05, 0.58, facing));
        return vec4(base * tint, alpha);
    }
    if (mode == 1.) {
        // Refined receivers already include a traced contact term.
        return vec4(0.095,0.065,0.105,tex.r*alpha*select(0.74,0.44,kind<0.));
    }
    if (mode == 2.) {
        // Several rooms stack broad additive decals on the same sunlit
        // surface. Leave headroom for the baked key and fixture light.
        var gain = 0.62;
        if (kind == -15.) {
            gain = 0.105*camera.daylight.w;
        } else if (kind == -11.) {
            gain = 0.23;
        } else if (kind == -9.) {
            let p = v.world.xz;
            let time = camera.eye.w;
            gain = 0.37 + 0.035*sin(dot(p,vec2(0.52,0.13))+time*1.26
                + sin(dot(p,vec2(-0.26,0.57))-time*0.87));
        } else if (kind == -1.) {
            gain = 0.35;
        }
        return vec4(tex.rgb * camera.daylight.rgb,alpha*gain);
    }
    if (material.color.a > 0.96 && tex.a < 0.43 && kind < 1.5) { discard; }
    let count = material.marks >> 3u;
    if (count != 0u) { base = deposited(base, v.rest, count); }
    let norm = normalize(v.normal+vec3(0.000001));
    let view = normalize(camera.eye.xyz-v.world);
    let key = normalize(camera.key.xyz);
    let ndl = clamp(dot(norm,key), -1., 1.);
    let hemi = norm.y*0.5+0.5;
    var col = base * (0.83 + 0.13*hemi + 0.105*max(0.,ndl));
    if (kind<0.) {
        col = scenery(v,tex.rgb,base,norm,view,key,u32(-kind));
    } else if (kind>0.5) {
        let light = smoothstep(-0.34,0.32,ndl);
        let rim = pow(clamp(1.-dot(norm,view),0.,1.),4.);
        let fill = select(vec3(0.68,0.67,0.75),vec3(0.86,0.77,0.76),kind>1.5);
        let gloss = pow(max(0.,dot(norm,normalize(key+view))),max(material.params.w,10.));
        col = base * mix(fill,vec3(1.06,1.035,1.02),light) +
              vec3(0.85,0.85,0.99)*(0.045*rim+gloss*material.params.z*0.65);
    }
    // Directional entries have w=0, point sources have w=1. Use a bounded
    // fill so the pre-lit background textures retain their original contrast.
    var fill_light = vec3(0.0);
    var weight = 0.0;
    for (var i = 0u; i < 4u; i = i + 1u) {
        let source = camera.emitters[i];
        let delta = source.xyz - v.world * source.w;
        let d2 = max(dot(delta, delta), 0.0001);
        let facing = max(dot(norm, delta * inverseSqrt(d2)), 0.0);
        let influence = camera.radiance[i].w / (1.0 + source.w * d2 * 0.00004);
        fill_light += camera.radiance[i].xyz * influence * (0.42 + 0.72 * facing);
        weight += influence;
    }
    let amount = select(0.10, 0.28, kind > 0.5);
    col = col * (1.0 - amount * min(weight, 1.0)) + base * fill_light * amount / max(1.0, weight);
    // Short-range occlusion and a narrow reflected edge in the moving
    // surface frame. Use depth as well as radius to avoid a painted ring.
    if (camera.contact_axis.w > 0. && (material.player_detail != 0u || kind > 1.5)) {
        let offset = v.world - camera.contact.xyz;
        if (dot(offset,offset) < 0.36) {
            let axis = camera.contact_axis.xyz;
            let height = dot(offset,axis);
            let radial = offset - height*axis;
            let gap = length(radial) - camera.contact.w;
            let across = normalize(radial + vec3(0.000001));
            let facing = select(-dot(norm,across), -dot(norm,axis), material.player_detail != 0u);
            let reach = 1. - smoothstep(0.015,0.18,abs(height) + 0.82*abs(gap));
            let fold = smoothstep(-0.72,0.75,facing);
            let shadow = reach * (0.22 + 0.32*fold);
            let sheen = pow(max(0.,dot(norm,normalize(key+view))),54.) * (1. - reach) *
                (1. - smoothstep(0.07,0.28,abs(gap)+abs(height)));
            col += camera.contact_axis.w * (vec3(0.16,0.13,0.12)*sheen - col*shadow*vec3(0.81,1.,0.97));
        }
    }
    // Bounded highlight response; key.w is zero for disabled or absent glare.
    let peak = max(max(col.r,col.g),col.b);
    col += col * smoothstep(0.68,1.12,peak) * min(camera.key.w * 0.12, 0.23);
    col *= camera.daylight.rgb;
    let distance_to_eye = distance(v.world,camera.eye.xyz);
    let fog = smoothstep(camera.fog.w*0.25,camera.fog.w,distance_to_eye);
    if (kind == -10. || kind == -16. || kind == -17.) {
        return vec4(mix(col,camera.fog.xyz,0.095*fog),alpha);
    }
    if (kind<0.) {
        // Roll off direct light by luminance scale instead of clipping the
        // individual channels to white on sand, white tiles and upholstery.
        let high = max(max(col.r,col.g),col.b);
        if (high>0.77) {
            let excess = high-0.77;
            col *= (0.77+0.23*excess/(0.23+excess))/high;
        }
        let air = smoothstep(86.,camera.fog.w*0.65,distance_to_eye);
        col = mix(col,camera.fog.xyz,0.22*air);
    }
    return vec4(mix(col,camera.fog.xyz,0.65*fog),alpha);
}

