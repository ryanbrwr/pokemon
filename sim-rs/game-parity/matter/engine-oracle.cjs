// Exercises Matter's wall contacts, sensors, free collisions and warm distance constraints.
const M=require(require.resolve("matter-js",{paths:[process.cwd()+"/.full-upstream"]}));
const fs=require("node:fs");
const bits=n=>{const b=Buffer.alloc(8);b.writeDoubleBE(n);return b.toString("hex")};
const all=[];
for(const mode of ["collisions","constraint","capture","remove-on-contact"]){
  M.Common._nextId=17; M.Common._seed=32;
  const e=M.Engine.create({gravity:{x:0,y:0}});
  const bs=[M.Bodies.rectangle(-10,0,10,200,{isStatic:true}),M.Bodies.circle(20,0,20),
    M.Bodies.circle(55,2,25,{restitution:0.3}),M.Bodies.circle(110,3,30,{isSensor:true})];
  M.Composite.add(e.world,bs);
  if(mode==="constraint") M.Composite.add(e.world,M.Constraint.create({bodyA:bs[1],bodyB:bs[2],length:14}));
  let events;
  for(const name of ["collisionStart","collisionActive","collisionEnd"]) M.Events.on(e,name,ev=>{
    for(const p of ev.pairs)events.push([name,p.id]);
    if(mode==="remove-on-contact" && name==="collisionStart" && !bs[2].captured){
      bs[2].captured=true;M.Composite.remove(e.world,bs[2]);
    }
    if(mode==="capture" && name==="collisionStart" && !bs[1].captured){
      bs[1].captured=true;M.Composite.add(e.world,M.Constraint.create({bodyA:bs[1],bodyB:bs[2]}));
      bs[1].collisionFilter.mask=0;bs[2].collisionFilter.mask=0
    }
  });
  const frames=[];
  for(let i=0;i<(mode==="remove-on-contact"?4:100);i++){
    if(i%7===0)M.Body.setVelocity(bs[1],{x:i%3===0?-2.0:1.9,y:0.131});
    if(i===40)M.Body.setPosition(bs[2],{x:114.1,y:4.12});
    if(i===76)M.Composite.remove(e.world,bs[3]);
    events=[]; M.Engine.update(e,[16,10,25][i%3]);
    frames.push({events,rows:bs.map(b=>[b.position.x,b.position.y,b.velocity.x,b.velocity.y,b.angle,b.angularVelocity,b.positionPrev.x,b.positionPrev.y,b.anglePrev,b.constraintImpulse.x,b.constraintImpulse.y,b.positionImpulse.x,b.positionImpulse.y,...b.axes.flatMap(v=>[v.x,v.y]),...b.vertices.flatMap(v=>[v.x,v.y])].map(bits))});
  }
  all.push({mode,frames});
}
fs.writeFileSync(process.argv[2] ?? __dirname+"/engine.json",JSON.stringify(all));
