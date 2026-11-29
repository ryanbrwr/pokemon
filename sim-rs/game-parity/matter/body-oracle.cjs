// Port differential for Matter.Body on the town's shapes and input operations.
const { Bodies, Body, Common, Engine } = require(require.resolve("matter-js",{paths:[process.cwd()+"/.full-upstream"]}));
const { writeFileSync } = require("node:fs");
const cases = [];
const v = p => [p.x,p.y];
const bits = n => { const b = Buffer.alloc(8); b.writeDoubleBE(n); return b.toString("hex") };
const signature = b => [
  b.id, b.mass, b.inertia, b.inverseMass, b.inverseInertia, b.density,
  ...v(b.position), ...v(b.positionPrev), ...v(b.velocity), b.angle, b.angularVelocity, b.speed,
  ...v(b.bounds.min), ...v(b.bounds.max), ...b.axes.flatMap(v), ...b.vertices.flatMap(v)
].map(bits);
for (const radius of [0,20,25,30]) {
  Common._nextId=9; Common._seed=3;
  Engine.create({ gravity:{x:0,y:0} });
  const b = radius ? Bodies.circle(335,235,radius) : Bodies.rectangle(-50,-70,2000,40,{isStatic:true});
  const frames = [signature(b)];
  Body.setPosition(b,{x:10.123,y:5.31},false); frames.push(signature(b));
  Body.setVelocity(b,{x:2.33,y:-1.78}); frames.push(signature(b));
  if(radius){
    for(const dt of [16,1,25,16,500/3]){
      Body.update(b,dt); Body.updateVelocities(b); frames.push(signature(b));
    }
  }
  cases.push({radius,frames,next:Common._nextId,seed:Common._seed});
}
writeFileSync(process.argv[2] ?? __dirname+"/bodies.json",JSON.stringify(cases));
