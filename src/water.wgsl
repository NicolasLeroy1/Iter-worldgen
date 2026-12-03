@group(0) @binding(0) var<storage,read> terrain:array<vec4<f32>>;
@group(0) @binding(1) var<storage,read_write> depth:array<f32>;
@group(0) @binding(2) var<storage,read_write> flux:array<vec4<f32>>;
@group(0) @binding(3) var<uniform> dims:vec4<u32>;

fn neighbor(p:vec2<u32>,d:u32)->u32 {
    var q=vec2<i32>(p);
    switch d {case 0u:{q.x--;}case 1u:{q.x++;}case 2u:{q.y--;}default:{q.y++;}}
    if any(q<vec2<i32>(0)) || any(q>=vec2<i32>(dims.xy)) {return 0xffffffffu;}
    return u32(q.x)+u32(q.y)*dims.x;
}
@compute @workgroup_size(8,8)
fn flow(@builtin(global_invocation_id) id:vec3<u32>){
    if any(id.xy>=dims.xy){return;}
    let i=id.x+id.y*dims.x;let h=depth[i]+terrain[i].y;var q=vec4<f32>(0);
    if h<=0.0 {flux[i]=vec4<f32>(0);return;}
    if terrain[i].z>0.0 {for(var d=0u;d<4u;d++){let k=neighbor(id.xy,d);
        if k!=0xffffffffu && terrain[k].z>0.0 {q[d]=terrain[i].w*max(0.0,(terrain[i].x+h)-(terrain[k].x+(depth[k]+terrain[k].y)));}
    }}
    let total=dot(q,vec4<f32>(1));flux[i]=q*min(1.0,0.5*h/max(1e-30,total));
}
@compute @workgroup_size(8,8)
fn gather(@builtin(global_invocation_id) id:vec3<u32>){
    if any(id.xy>=dims.xy){return;}
    let i=id.x+id.y*dims.x;var h=depth[i]+terrain[i].y;
    for(var d=0u;d<4u;d++){let k=neighbor(id.xy,d);if k!=0xffffffffu{h+=flux[k][d^1u]-flux[i][d];}}
    depth[i]=h;
}
