// Premultiplied linear Rec.709. Textures are reusable, float RGBA16, no read/write aliasing.
@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var dst: texture_2d<f32>;
@group(0) @binding(2) var out_tex: texture_storage_2d<rgba16float, write>;
struct Params { opacity: f32, mode: u32, _pad: vec2<u32> };
@group(0) @binding(3) var<uniform> p: Params;
@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
  let size = textureDimensions(src);
  if (gid.x >= size.x || gid.y >= size.y) { return; }
  let xy = vec2<i32>(gid.xy);
  let a = textureLoad(src, xy, 0) * p.opacity;
  let b = textureLoad(dst, xy, 0);
  let s = a.rgb / max(a.a, 1e-8);
  let d = b.rgb / max(b.a, 1e-8);
  var blend = s;
  switch p.mode {
    case 1u: { blend = s * d; }
    case 2u: { blend = vec3<f32>(1.) - (vec3<f32>(1.)-s)*(vec3<f32>(1.)-d); }
    case 3u: { blend = select(2.*s*d, vec3<f32>(1.)-2.*(vec3<f32>(1.)-s)*(vec3<f32>(1.)-d), d > vec3<f32>(0.5)); }
    case 4u: { blend = min(s+d, vec3<f32>(1.)); }
    default: {}
  }
  let rgb = (1.-b.a)*a.rgb + (1.-a.a)*b.rgb + a.a*b.a*blend;
  textureStore(out_tex, xy, vec4<f32>(rgb, a.a+b.a*(1.-a.a)));
}
