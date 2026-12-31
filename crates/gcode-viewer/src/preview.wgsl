// libvgcode Shaders.hpp, SegmentTemplate.cpp and OptionTemplate.cpp
struct Camera { view: mat4x4f, projection: mat4x4f, eye: vec4f, section: vec4f }
@group(0) @binding(0) var<uniform> camera: Camera;
struct In {
 @location(0) a:vec4f, @location(1) b:vec4f, @location(2) hw:vec4f,
 @location(3) ca:vec4f, @location(4) cb:vec4f, @location(5) prev:vec4f, @location(6) next:vec4f,
}
struct Out {
 @builtin(position) clip:vec4f, @location(0) color:vec4f, @location(1) world:vec3f,
 @location(2) @interpolate(flat) a:vec3f, @location(3) @interpolate(flat) line:vec3f,
 @location(4) @interpolate(flat) hw:vec4f, @location(5) @interpolate(flat) start:vec3f,
 @location(6) @interpolate(flat) end:vec3f,
}
const light = vec3f(-0.4574957,0.4574957,0.7624929);
const front = vec3f(0.6985074,0.1397015,0.6985074);
const up = vec3f(0,0,1);
const ids = array(0,1,2,0,2,3,0,3,4,0,4,5,0,5,6,0,6,1,5,4,7,5,7,6);
const signs = array(vec2f(1,0),vec2f(0,1),vec2f(0),vec2f(0,-1),vec2f(0,-1),vec2f(1,0),vec2f(0,1),vec2f(0),
 vec2f(0,1),vec2f(-1,0),vec2f(0),vec2f(1,0),vec2f(1,0),vec2f(0,1),vec2f(-1,0),vec2f(0));
fn bisector(delta:vec3f,dir:vec3f,valid:f32)->vec3f {
 if valid>0 && dot(delta,delta)>1e-8 {
  let n=normalize(delta)+dir;
  if dot(n,n)>1e-4 {return normalize(n);}
 }
 return vec3f(0);
}
@vertex fn vertex(i:In,@builtin(vertex_index) index:u32)->Out {
 var o:Out;
 var p=i.a.xyz;
 var n=up;
 var c=i.ca;
 if i.b.w==3 {
  p=array(i.a.xyz,i.b.xyz,i.hw.xyz)[index];
  n=array(i.cb.xyz,i.prev.xyz,i.next.xyz)[index];
 }else if i.b.w==1 {
  let k=index%6u;
  let angle=f32(index/6u+select(0u,1u,k==2u||k==4u))*6.283184/16.;
  n=select(vec3f(cos(angle),sin(angle),0),select(up,-up,k==3u),k%3u==0u);
  p+=0.5*n*i.hw.yyx;
 }else{
  let id=ids[index];let first=id<4;
  let line=i.b.xyz-i.a.xyz;
  let d=select(normalize(line),vec3f(1,0,0),length(line)<1e-4);
  let right=normalize(select(cross(d,up),cross(vec3f(1,0,0),d),abs(d.z)>0.9));
  let top=normalize(cross(right,d));
  let near_a=distance(camera.eye.xyz,i.a.xyz)<distance(camera.eye.xyz,i.b.xyz);
  let view=normalize(select(i.b.xyz,i.a.xyz,near_a)-camera.eye.xyz);
  let near_hw=select(i.hw.zw,i.hw.xy,near_a);
  let diag=normalize(near_hw.x*top+near_hw.y*right);
  let vertical=abs(dot(view,top))/abs(dot(diag,top))>abs(dot(view,right))/abs(dot(diag,right));
  let s=signs[id+select(0,8,vertical)]*sign(vec2f(dot(-view,right),dot(-view,top)));
  let hw=0.5*select(i.hw.zw,i.hw.xy,first);
  let endpoint=select(i.b.xyz,i.a.xyz,first);
  p=endpoint+s.x*hw.y*right+s.y*hw.x*top;
  o.a=i.a.xyz;o.line=line;o.hw=i.hw;
  let prev=i.a.xyz-i.prev.xyz;let next=i.next.xyz-i.b.xyz;
  o.start=bisector(prev,d,i.prev.w);o.end=bisector(next,d,i.next.w);
  if id==2||id==7 {
   let into=select(line,prev,first);let onto=select(next,line,first);
   let joint=select(o.end,o.start,first);
   var angle=0.;
   if dot(joint,joint)>0 {angle=atan2(into.x*onto.y-into.y*onto.x,dot(into,onto));}
   p+=select(1.,-1.,first)*d*hw.y*select(sin(abs(angle)*0.5),1.,angle==0.);
   p+=sign(angle)*hw.y*right*cos(abs(angle)*0.5);
  }
  n=normalize(p-endpoint);c=select(i.cb,i.ca,first);c.a=i.ca.a;
  if c.a<1. {
   let path=1./max(abs(dot(view,top))/i.hw.x+abs(dot(view,right))/i.hw.y,0.001);
   c.a=min(1.-pow(1.-c.a,min(path/0.4,16.)),0.999);
  }
 }
 o.world=p;
 var eye=camera.view*vec4f(p,1);eye.z+=i.a.w;
 let normal=(camera.view*vec4f(n,0)).xyz;
 let diffuse=max(dot(normal,light),0.)*0.48;
 var intensity=0.35+diffuse+0.12*max(dot(normal,front),0.);
 if i.b.w==1 {
  intensity=0.55+diffuse+0.18*max(dot(normal,front),0.)+0.075*pow(max(dot(-normalize(eye.xyz),reflect(-light,normal)),0.),20.);
 }
 o.color=vec4f(c.rgb*intensity,c.a);
 o.clip=camera.projection*eye;o.clip.z=(o.clip.z+o.clip.w)*0.5;
 return o;
}
struct Shell { @location(0) a:vec3f, @location(1) b:vec3f, @location(2) c:vec3f, @location(3) color:vec3f }
// gouraud_light with the emission of GCodeViewer::render_shells. The eye carries the opacity.
@vertex fn shell(i:Shell,@builtin(vertex_index) index:u32)->Out {
 var o:Out;
 let p=array(i.a,i.b,i.c)[index];
 let eye=camera.view*vec4f(p,1);
 let normal=(camera.view*vec4f(normalize(cross(i.b-i.a,i.c-i.a)),0)).xyz;
 let intensity=0.4+max(dot(normal,light),0.)*0.48+max(dot(normal,front),0.)*0.18;
 let shine=0.075*pow(max(dot(-normalize(eye.xyz),reflect(-light,normal)),0.),20.);
 o.world=p;
 o.color=vec4f(i.color*intensity+shine,camera.eye.w);
 o.clip=camera.projection*eye;o.clip.z=(o.clip.z+o.clip.w)*0.5;
 return o;
}
@fragment fn fragment(i:Out)->@location(0) vec4f {
 if dot(camera.section.xyz,i.world)>camera.section.w {discard;}
 let delta=i.world-i.a;
 if -dot(i.start,delta)>0.02||dot(i.end,delta-i.line)>0.02 {discard;}
 let len2=dot(i.line,i.line);
 var gloss=0.;
 if len2>1e-8 {
  let t=clamp(dot(delta,i.line)/len2,0.,1.);
  let hw=0.5*mix(i.hw.xy,i.hw.zw,t);
  let r=(delta-t*i.line)/(hw.yyx*hw.yyx);
  let n=select(up,normalize(r),dot(r,r)>1e-12);
  let across=(camera.view*vec4f(n-dot(n,i.line)/len2*i.line,0)).xyz;
  let v=select(-normalize((camera.view*vec4f(i.world,1)).xyz),up,camera.projection[3][3]==1.);
  if dot(across,across)>1e-8 {gloss=0.6*dot(across,across)*pow(max(dot(v,reflect(-light,normalize(across))),0.),80.);}
 }
 return vec4f(clamp(i.color.rgb,vec3f(0),vec3f(1))*i.color.a+gloss,i.color.a);
}
