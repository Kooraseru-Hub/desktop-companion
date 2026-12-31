// Author a static seated humanoid test pose on the workshop animation skeleton.
const fs = require('node:fs');
const [input, output] = process.argv.slice(2);
const glb = fs.readFileSync(input);
const model = JSON.parse(glb.subarray(20, 20 + glb.readUInt32LE(12)));
const bones = model.extensions.VRMC_vrm_animation.humanoid.humanBones;
const animation = { channels: [], samplers: [] };
const values = [0, 1];
model.bufferViews = [{ buffer: 0, byteOffset: 0, byteLength: 8 }];
model.accessors = [{ bufferView: 0, componentType: 5126, count: 2, type: 'SCALAR', min: [0], max: [1] }];
for (const [name, [pitch, roll]] of Object.entries({
  leftUpperLeg: [-90, 0], rightUpperLeg: [-90, 0], leftLowerLeg: [90, 0], rightLowerLeg: [90, 0],
  leftUpperArm: [0, -70], rightUpperArm: [0, 70],
})) {
  const x = pitch * Math.PI / 360;
  const z = roll * Math.PI / 360;
  const rotation = [Math.sin(x) * Math.cos(z), -Math.sin(x) * Math.sin(z), Math.cos(x) * Math.sin(z), Math.cos(x) * Math.cos(z)];
  const bufferView = model.bufferViews.length;
  model.bufferViews.push({ buffer: 0, byteOffset: values.length * 4, byteLength: 32 });
  values.push(...rotation, ...rotation);
  const accessor = model.accessors.length;
  model.accessors.push({ bufferView, componentType: 5126, count: 2, type: 'VEC4' });
  const sampler = animation.samplers.length;
  animation.samplers.push({ input: 0, output: accessor });
  animation.channels.push({ sampler, target: { node: bones[name].node, path: 'rotation' } });
}
model.animations = [animation];
const binary = Buffer.alloc(values.length * 4);
values.forEach((value, index) => binary.writeFloatLE(value, index * 4));
model.buffers = [{ byteLength: binary.length }];
const document = Buffer.from(JSON.stringify(model));
const padded = Buffer.alloc(Math.ceil(document.length / 4) * 4, 0x20);
document.copy(padded);
const header = Buffer.alloc(20);
header.write('glTF');
header.writeUInt32LE(2, 4);
header.writeUInt32LE(28 + padded.length + binary.length, 8);
header.writeUInt32LE(padded.length, 12);
header.write('JSON', 16);
const binHeader = Buffer.alloc(8);
binHeader.writeUInt32LE(binary.length);
binHeader.write('BIN\0', 4);
fs.writeFileSync(output, Buffer.concat([header, padded, binHeader, binary]));
