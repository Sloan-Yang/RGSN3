//! Model coordinates are fractions of standing height. The head and its
//! accessories have their own coordinate system, one unit per head radius.
use super::{mesh::{Mesh, CREAM, GOLD, INK, PRINT}, Shape, Side, COVER, EYE, HEAD, LID, PAD, SIDES, TORSO};
use crate::scene::Batch;
use glam::{vec3, Quat, Vec3};
use std::f32::consts::FRAC_PI_2;

struct Style {
    skin: u32,
    hair: u32,
    shine: u32,
    iris: u32,
    coat: u32,
    trim: u32,
    denim: u32,
    bow: u32,
    part: f32,
    bunches: bool,
}

impl Style {
    fn new(seed: u64) -> Self {
        // Mix even sequential birth IDs; the hair, eye and fabric choices
        // stay independent and don't get randomized again at a birthday.
        let mut s = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
        s = (s ^ s >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        s = (s ^ s >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        s ^= s >> 31;
        let (hair,shine) = [(0x423448,0x76566a),(0x703e35,0xb46b4b),
            (0x292c42,0x585576),(0x99563d,0xd8915d),(0x563649,0x995d6b)][(s%5) as usize];
        let (coat,trim,denim,bow) = [
            (0x54b0ad,0x276975,0x324064,0xf67568), (0xe58477,0xa54c53,0x3c4767,0xffc755),
            (0xffbb52,0xb16435,0x3b5774,0x48bba5), (0x9490dc,0x56518e,0x333759,0xfa8c98),
            (0x75a4de,0x384f8a,0x3a3e62,0xf08f4c), (0x86b76a,0x427463,0x334966,0xf97466),
        ][((s>>8)%6) as usize];
        Self { skin: [0xffdcc0,0xf7c7ac,0xe4a27c,0xffd1b6][((s>>16)&3) as usize],
            iris: [0xb76e3b,0x3d9ca1,0x7084c1,0x946593][((s>>24)&3) as usize],
            hair, shine, coat, trim, denim, bow, part: if s&0x8000 == 0 { 1. } else { -1. },
            bunches: s&0x100000 != 0 }
    }
}

pub(super) fn build(d: &Shape, seed: u64) -> Batch {
    let st = Style::new(seed);
    let mut m = Mesh::new(d.h, d.baby);
    m.local(Vec3::Y*d.center, d.r, Quat::IDENTITY, |m| {
        face(m,d,&st);
        hair(m,d,&st);
    });
    if d.baby { swaddle(&mut m,&st); }
    else {
        coat(&mut m,d,&st);
        for side in SIDES { limbs(&mut m,d,&st,side); }
    }
    m.finish(st.iris, st.skin, d.baby.then_some(st.coat))
}

fn cheek(x: f32, y: f32, depth: f32) -> Vec3 {
    vec3(x,y,0.875*(1.-(x/0.92).powi(2)-(y/0.94).powi(2)).sqrt()+depth)
}

fn face(m: &mut Mesh, d: &Shape, st: &Style) {
    m.ball(HEAD, st.skin, Vec3::ZERO, vec3(0.92,0.94,0.875), 32);
    let (y,w,h) = (d.eye, 0.199-0.016*d.growth, d.eye_h);
    for s in [-1.,1.] {
        m.ball(HEAD,st.skin,vec3(s*0.89,-0.17,0.015),vec3(0.147,0.197,0.119),12);
        m.ball(HEAD,0xd9877a,vec3(s*0.965,-0.18,0.099),vec3(0.049,0.096,0.031),10);
        m.patch(HEAD,false,|u,v,z| cheek(s*0.487+0.196*u, y-0.247+0.092*v, z));
        m.patch(EYE,true,|u,v,z| cheek(s*0.352+w*u, y+h*v,z));
        let lid = [-1.,-0.7,-0.27,0.14,0.57,0.88,1.09].map(|u: f32| {
            let rise = (1.-u*u).max(0.).sqrt();
            cheek(s*(0.352+w*u), y+h*(0.87*rise+0.04*u), 0.029)
        });
        m.seam(LID,INK,0.019,&lid);
        let brow = [-1.,-0.5,0.,0.5,1.].map(|u| {
            cheek(s*(0.35+0.155*u),y+h+0.127-0.043*u*u-0.02*u,0.009)
        });
        m.seam(HEAD,st.hair,0.018,&brow);
    }
    m.ball(HEAD,st.skin,cheek(0.,y-0.165,-0.013),vec3(0.058,0.051,0.055),10);
    let smile = [-1.,-0.69,-0.31,0.,0.31,0.69,1.].map(|u| {
        cheek(u*0.131,y-0.393+0.049*u*u,0.012)
    });
    m.seam(HEAD,0x843f46,0.019,&smile);
}

fn bow(m: &mut Mesh, b: usize, color: u32) {
    for s in [-1.,1.] {
        m.local(Vec3::ZERO,1.,Quat::from_rotation_z(0.21*s),|m| {
            m.ball(b,color,vec3(0.119*s,0.,0.),vec3(0.137,0.111,0.061),10);
            m.ball(b,CREAM,vec3(0.119*s,0.,0.044),vec3(0.061,0.022,0.022),8);
        });
        m.local(vec3(s*0.06,-0.099,0.),1.,Quat::from_rotation_z(0.58*s),|m| {
            m.ball(b,color,Vec3::ZERO,vec3(0.047,0.119,0.035),8);
        });
    }
    m.ball(b,GOLD,Vec3::Z*0.05,Vec3::splat(0.072),10);
}

// A tapered lock follows a quadratic centreline, not a small sphere pasted
// on the scalp. The first control point is the tip, the last the root.
fn lock(m: &mut Mesh, color: u32, [a,b,c]: [Vec3;3], width: f32, depth: f32) {
    m.loft(HEAD,color,10,7,|i,x,z| {
        let t = i as f32/7.;
        let r = [0.,0.36,0.71,0.92,1.,0.91,0.63,0.][i as usize];
        a.lerp(b,t).lerp(b.lerp(c,t),t) + vec3(width*x,0.,depth*z)*r
    });
}

fn hair(m: &mut Mesh, d: &Shape, st: &Style) {
    let part = st.part;
    let cap = if d.baby { st.coat } else { st.hair };
    // Raised front hairline; behind the ears the same rings descend to
    // the nape, hiding the open ends of the fringe and side locks.
    let scalp = |t: f32,x: f32,z: f32| {
        let brim = -0.84 + 1.18*z.max(0.).powi(2);
        let (y,r) = (brim+(FRAC_PI_2-brim)*t).sin_cos();
        vec3(1.035*x*r,0.08+1.02*y,1.014*z*r-0.074)
    };
    m.loft(HEAD,cap,28,11,|i,x,z| {
        if i == 0 { return vec3(0.,-0.49,-0.15); }
        scalp((i-1) as f32/10.,x,z)
    });
    if d.baby {
        m.loft(HEAD,CREAM,28,5,|i,x,z| {
            if i == 0 { return vec3(0.,-0.49,-0.12); }
            if i == 5 { return vec3(0.,0.34,-0.12); }
            let p = scalp([0.,0.,0.016,0.071,0.093][i as usize],x,z);
            p + (p-Vec3::Y*0.08)*[0.,-0.025,0.032,0.037,-0.018][i as usize]
        });
        for s in [-1.,1.] {
            m.ball(HEAD,st.trim,vec3(s*0.665,0.792,-0.15),vec3(0.244,0.248,0.22),14);
            m.ball(HEAD,CREAM,vec3(s*0.707,0.84,-0.006),vec3(0.145,0.152,0.105),12);
        }
        lock(m,st.hair,[vec3(-0.13*part,0.157,0.876),vec3(0.181*part,0.34,0.926),
             vec3(0.,0.546,0.63)],0.132,0.091);
        return;
    }
    for s in [-1.,1.] {
        lock(m,st.hair,[vec3(s*0.82,-0.56,0.319),vec3(s*0.9,-0.031,0.53),
             vec3(s*0.63,0.71,0.426)],0.149,0.166);
        if st.bunches && !d.teen {
            lock(m,st.hair,[vec3(s*1.14,-0.808,-0.32),vec3(s*1.45,-0.16,-0.42),
                 vec3(s*0.81,0.36,-0.32)],0.231,0.303);
            m.ball(HEAD,st.bow,vec3(s*0.98,0.199,-0.278),Vec3::splat(0.163),12);
        } else {
            lock(m,st.hair,[vec3(s*0.727,if d.teen {-1.141} else {-0.816},-0.23),
                 vec3(s*1.019,-0.23,-0.392),vec3(s*0.55,0.773,-0.24)],0.225,0.36);
        }
    }
    for i in -2..=2 {
        let k = i as f32;
        let x = k*0.308;
        let y = if i == -2 || i == 2 { 0.082 } else { 0.194+0.054*k.abs() };
        let z = 0.897-0.61*x*x;
        lock(m,if i == -2 { st.shine } else { st.hair },[
            vec3(x*part,y,z),vec3((x+0.23)*part,0.544,z+0.174),
            vec3((0.57*x+0.085)*part,0.979,0.318)],0.223,0.148);
    }
    for i in -1..=1 {
        let x = i as f32*0.282;
        let z = 0.93-0.25*x*x;
        m.seam(HEAD,st.shine,0.012,&[vec3((x+0.047)*part,0.523,z),
            vec3((x+0.107)*part,0.637,z-0.084),vec3((x+0.117)*part,0.69,z-0.146)]);
    }
    m.local(vec3(part*0.733,0.41,0.641),1.,Quat::from_rotation_y(part*0.65)*Quat::from_rotation_z(-part*0.38),|m| {
        if d.teen {
            for y in [0.,0.092] {
                m.ball(HEAD,if y == 0. { GOLD } else { st.bow },vec3(0.,y,0.),vec3(0.167,0.032,0.041),10);
            }
        } else { bow(m,HEAD,st.bow); }
    });
}

fn swaddle(m: &mut Mesh, st: &Style) {
    m.form(TORSO,PRINT,24,&[
        [0.,0.,0.,0.],[0.02,0.08,0.08,0.],[0.062,0.129,0.12,0.],
        [0.145,0.161,0.141,0.],[0.293,0.18,0.156,0.],[0.467,0.184,0.165,0.],
        [0.57,0.172,0.154,0.],[0.637,0.136,0.127,0.],[0.686,0.,0.,0.],
    ]);
    // Rolled, overlapping bias edges of the wrap. The centre knot sits
    // below the chin, leaving the baby's entire face free.
    for s in [-1.,1.] {
        let edge = [vec3(0.135*s,0.608,0.04),vec3(0.10*s,0.586,0.124),
            vec3(0.041*s,0.55,0.154),vec3(-0.031*s,0.495,0.164),
            vec3(-0.124*s,0.402,0.123),vec3(-0.173*s,0.362,0.053)];
        m.seam(TORSO,st.trim,0.024,&edge);
        m.seam(TORSO,CREAM,0.019,&edge.map(|p|p+vec3(0.,0.01,0.008)));
    }
    m.local(vec3(0.,0.514,0.193),0.38,Quat::IDENTITY,|m|bow(m,TORSO,st.bow));
    // The same quilt lies flat on the floor and folds under the carried
    // bundle. The chart is centred on the blanket rather than the feet.
    m.local(Vec3::Y*0.3,0.18,Quat::IDENTITY,|m| blanket(m,st));
}

fn blanket(m: &mut Mesh, st: &Style) {
    m.form(PAD,st.trim,28,&[
        [-0.051,0.,0.,0.],[-0.049,0.238,0.52,0.],[-0.031,0.295,0.602,0.],
        [0.,0.299,0.611,0.],[0.017,0.282,0.573,0.],[0.021,0.,0.,0.],
    ]);
    m.form(PAD,CREAM,28,&[
        [0.001,0.,0.,0.],[0.01,0.291,0.604,0.],[0.024,0.295,0.597,0.],
        [0.046,0.273,0.561,0.],[0.053,0.198,0.474,0.],[0.056,0.,0.,0.],
    ]);
    // Opaque nursing shawl. Its own joint keeps the upper edge at the
    // shoulders while the infant and the supporting wrists rock together.
    m.form(COVER,st.coat,24,&[
        [-0.61,0.,0.,0.193],[-0.56,0.288,0.161,0.192],[-0.507,0.365,0.205,0.183],
        [-0.302,0.385,0.284,0.183],[-0.139,0.374,0.282,0.158],
        [0.002,0.308,0.201,0.087],[0.064,0.175,0.135,0.044],[0.068,0.,0.,0.044],
    ]);
    m.seam(COVER,CREAM,0.012,&[vec3(-0.245,0.025,0.176),vec3(-0.14,0.007,0.268),
        vec3(0.,-0.023,0.321),vec3(0.14,0.007,0.268),vec3(0.245,0.025,0.176)]);
}

fn coat(m: &mut Mesh, d: &Shape, st: &Style) {
    let (a,b) = (d.hip,d.shoulder);
    let hem = a - if d.teen { 0.022 } else { 0.062 };
    let width = if d.teen { 0.109 } else { 0.129 };
    m.ball(TORSO,st.skin,vec3(0.,b+0.042,0.),vec3(0.038,0.082,0.038),14);
    m.form(TORSO,st.coat,20,&[
        [hem,0.,0.,0.],[hem+0.002,width,0.086,0.],[hem+0.014,width,0.088,0.],
        [a+0.058,0.103,0.078,0.],[b-0.099,0.104,0.074,0.],
        [b-0.034,0.113,0.074,0.],[b,0.119,0.066,0.],[b+0.028,0.08,0.05,0.],
        [b+0.036,0.,0.,0.],
    ]);
    m.form(TORSO,st.trim,20,&[
        [hem-0.002,0.,0.,0.],[hem,width+0.002,0.087,0.],[hem+0.011,width+0.002,0.09,0.],
        [hem+0.015,0.,0.,0.],
    ]);
    m.ball(TORSO,CREAM,vec3(0.,b+0.025,0.),vec3(0.068,0.029,0.066),16);
    if d.teen {
        // Stand collar, two-tone hood and a centre placket.
        m.ball(TORSO,st.trim,vec3(0.,b-0.019,-0.064),vec3(0.114,0.074,0.061),18);
        m.seam(TORSO,st.trim,0.007,&[vec3(0.,hem+0.012,0.087),vec3(0.,a+0.058,0.078),
            vec3(0.,b-0.099,0.074),vec3(0.,b-0.034,0.074),vec3(0.,b+0.013,0.061)]);
        m.ball(TORSO,GOLD,vec3(0.,b-0.029,0.082),vec3(0.007,0.016,0.004),8);
        for s in [-1.,1.] {
            m.seam(TORSO,st.trim,0.006,&[vec3(0.042*s,a+0.025,0.073),vec3(0.07*s,a+0.08,0.058)]);
            m.seam(TORSO,CREAM,0.004,&[vec3(0.055*s,b+0.024,0.045),
                vec3(0.042*s,b-0.014,0.069),vec3(0.034*s,b-0.063,0.075)]);
        }
    } else {
        m.ball(TORSO,CREAM,vec3(0.,b+0.002,0.014),vec3(0.098,0.056,0.062),18);
        for s in [-1.,1.] {
            m.seam(TORSO,st.trim,0.013,&[vec3(0.048*s,b-0.064,0.064),
                vec3(0.061*s,b-0.021,0.071),vec3(0.077*s,b+0.021,0.052),
                vec3(0.074*s,b+0.035,0.),vec3(0.057*s,b+0.004,-0.054),vec3(0.048*s,b-0.065,-0.063)]);
            m.ball(TORSO,GOLD,vec3(0.052*s,b-0.054,0.079),Vec3::splat(0.009),8);
        }
        m.ball(TORSO,st.trim,vec3(0.,a+0.066,0.071),vec3(0.061,0.045,0.014),14);
        m.seam(TORSO,CREAM,0.003,&[vec3(-0.054,a+0.083,0.077),vec3(0.,a+0.084,0.086),vec3(0.054,a+0.083,0.077)]);
        // Small daisy appliqué on the patch pocket.
        for (x,y) in [(0.,1.),(1.,0.),(0.,-1.),(-1.,0.)] {
            m.ball(TORSO,CREAM,vec3(x*0.011,a+0.057+y*0.011,0.086),Vec3::splat(0.007),8);
        }
        m.ball(TORSO,GOLD,vec3(0.,a+0.057,0.09),Vec3::splat(0.008),8);
    }
}

fn limbs(m: &mut Mesh, d: &Shape, st: &Style, side: Side) {
    let (a,e,w) = (d.shoulder,d.elbow,d.wrist);
    m.local(Vec3::X*(d.sx*side.sign),1.,Quat::IDENTITY,|m| {
        m.hinge(side.arm,side.forearm,e,0.036,|m| {
            m.form(side.arm,if d.teen { st.coat } else { CREAM },14,&[
                [w,0.,0.,0.],[w+0.005,0.027,0.027,0.],[w+0.034,0.034,0.034,0.],
                [e-0.038,0.034,0.035,0.],[e,0.035,0.037,0.],[e+0.038,0.035,0.036,0.],
                [a-0.039,0.039,0.043,0.],[a-0.004,0.04,0.044,0.],
                [a+0.018,0.031,0.032,0.],[a+0.029,0.,0.,0.],
            ]);
        });
        m.form(side.forearm,st.trim,12,&[
            [w-0.007,0.,0.,0.],[w-0.005,0.027,0.029,0.],
            [w+0.014,0.034,0.034,0.],[w+0.018,0.,0.,0.],
        ]);
        m.ball(side.forearm,st.skin,vec3(0.,w-0.026,0.003),vec3(0.022,0.041,0.025),12);
        m.ball(side.forearm,st.skin,vec3(-side.sign*0.013,w-0.02,0.021),vec3(0.011,0.02,0.012),10);
    });
    let (a,k,f) = (d.hip,d.knee,d.ankle);
    m.local(Vec3::X*(d.lx*side.sign),1.,Quat::IDENTITY,|m| {
        let leg = if d.teen { 0.043 } else { 0.035 };
        m.hinge(side.thigh,side.calf,k,0.036,|m| {
            m.form(side.thigh,st.denim,14,&[
                [f-0.021,0.,0.,0.],[f+0.006,leg*0.78,leg*0.84,0.],
                [f+0.034,leg*0.96,leg,0.],[k-0.045,leg,leg*1.12,-0.003],
                [k,leg,leg*1.1,0.],[k+0.044,leg*1.1,leg*1.19,0.],
                [a-0.024,0.051,0.054,0.],[a+0.007,0.052,0.062,0.],[a+0.045,0.,0.,0.],
            ]);
        });
        m.form(side.calf,if d.teen { st.trim } else { CREAM },12,&[
            [f,0.,0.,0.],[f+0.003,leg,leg,0.],[f+0.023,leg*1.04,leg*1.04,0.],
            [f+0.029,0.,0.,0.],
        ]);
        m.form(side.foot,CREAM,16,&[
            [0.,0.,0.,0.032],[0.,0.039,0.078,0.032],[0.005,0.045,0.084,0.032],
            [0.016,0.044,0.083,0.032],[0.019,0.,0.,0.032],
        ]);
        m.form(side.foot,if d.teen { st.trim } else { st.bow },16,&[
            [0.01,0.,0.,0.032],[0.015,0.043,0.082,0.032],[0.028,0.043,0.081,0.032],
            [0.041,0.041,0.074,0.025],[0.062,0.037,0.044,0.],
            [0.067,0.033,0.04,0.],[0.067,0.,0.,0.],
        ]);
        for t in [0.,1.] {
            let p = vec3(0.,0.054-t*0.008,0.064+t*0.019);
            m.seam(side.foot,CREAM,0.004,&[p+vec3(-0.026,-0.005,-0.012),p,p+vec3(0.026,-0.005,-0.012)]);
        }
    });
}
