// A small robot arm as URDF, and its meshes as STL and Collada, all written for
// these tests. In metres, as robots are.
import { binary, block } from "./shapes.mjs";

const scaled = (tris, s) => tris.map((t) => t.map((p) => p.map((v) => v * s)));
// the upper arm: 60 x 40 x 200 mm, standing on its joint
export const arm = () => binary(scaled(block([-30, -20, 0], [30, 20, 200]), 0.001));

// a cube's corners, each with its face's normal
const CUBE = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]].flatMap(([a, b, c, d], n) => [a, b, c, a, c, d].map((k) => `${k} ${n}`)).join(" ");
// the hand, in centimetres: a palm and two fingers of one shape, one of them mirrored
export const hand = ({ unit = 0.01, p = CUBE, node = "" } = {}) => Buffer.from(`<?xml version="1.0"?>
<COLLADA xmlns="http://www.collada.org/2005/11/COLLADASchema" version="1.4.1">
<asset><unit name="centimeter" meter="${unit}"/><up_axis>Y_UP</up_axis></asset>
<library_effects><effect id="blue-fx"><profile_COMMON><technique sid="c"><lambert><diffuse><color>0.1 0.3 0.8 1</color></diffuse></lambert></technique></profile_COMMON></effect></library_effects>
<library_materials><material id="blue"><instance_effect url="#blue-fx"/></material></library_materials>
<library_geometries><geometry id="cube"><mesh>
<source id="at"><float_array id="at-a" count="24">0 0 0 1 0 0 0 1 0 1 1 0 0 0 1 1 0 1 0 1 1 1 1 1</float_array><technique_common><accessor source="#at-a" count="8" stride="3"/></technique_common></source>
<source id="nor"><float_array id="nor-a" count="18">0 0 -1 0 0 1 0 -1 0 0 1 0 -1 0 0 1 0 0</float_array><technique_common><accessor source="#nor-a" count="6" stride="3"/></technique_common></source>
<vertices id="v"><input semantic="POSITION" source="#at"/></vertices>
<triangles count="12" material="skin"><input semantic="VERTEX" source="#v" offset="0"/><input semantic="NORMAL" source="#nor" offset="1"/><p>${p}</p></triangles>
</mesh></geometry></library_geometries>
<library_nodes><node id="finger"><scale>1 2 6</scale><instance_geometry url="#cube"><bind_material><technique_common><instance_material symbol="skin" target="#blue"/></technique_common></bind_material></instance_geometry></node></library_nodes>
<library_visual_scenes><visual_scene id="s">
<node id="palm"><matrix>8 0 0 -4 0 4 0 -2 0 0 2 0 0 0 0 1</matrix><instance_geometry url="#cube"/></node>
<node id="left"><translate>-4 -1 2</translate><instance_node url="#finger"/></node>
<node id="right"><translate>4 -1 2</translate><scale>-1 1 1</scale><instance_node url="#finger"/></node>${node}
</visual_scene></library_visual_scenes>
<scene><instance_visual_scene url="#s"/></scene></COLLADA>`);

export const robot = ({ elbow = "0 0 0.2", lower = "-1.5", more = "" } = {}) => Buffer.from(`<?xml version="1.0"?>
<!-- an arm on a round foot -->
<robot name="arm">
  <material name="orange"><color rgba="0.95 0.45 0.1 1"/></material>
  <link name="foot"><visual><origin xyz="0 0 0.025"/><geometry><cylinder radius="0.1" length="0.05"/></geometry><material name="grey"><color rgba="0.4 0.42 0.45 1"/></material></visual></link>
  <link name="upper"><visual><geometry><mesh filename="package://arm_parts/meshes/arm.stl"/></geometry><material name="orange"/></visual>
    <visual><origin xyz="0 0 0.2"/><geometry><sphere radius="0.035"/></geometry></visual></link>
  <link name="lower"><visual><origin xyz="0 0 0.075" rpy="0 0 0"/><geometry><box size="0.04 0.03 0.15"/></geometry><material name="orange"/></visual></link>
  <link name="hand"><visual><geometry><mesh filename="../meshes/hand.dae"/></geometry></visual></link>
  <joint name="turn" type="continuous"><parent link="foot"/><child link="upper"/><origin xyz="0 0 0.05"/><axis xyz="0 0 1"/></joint>
  <joint name="bend" type="revolute"><parent link="upper"/><child link="lower"/><origin xyz="${elbow}" rpy="0 1.5707963267948966 0"/><axis xyz="0 1 0"/><limit lower="${lower}" upper="1.5" effort="1" velocity="1"/></joint>
  <joint name="wrist" type="fixed"><parent link="lower"/><child link="hand"/><origin xyz="0 0 0.15"/></joint>
  <transmission name="t"><joint name="turn"><hardwareInterface>x</hardwareInterface></joint></transmission>
${more}</robot>
`);
