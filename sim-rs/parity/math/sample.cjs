// Generate reference values with the Node executable used by the worker.
const fs=require("node:fs");
const output=process.argv[2];
if (!output) throw Error("pass an output .bin path");
let seed=20261125;
const rand=()=>{seed=(Math.imul(seed,1664525)+1013904223)>>>0;return seed/2**32};
const rows=[];
const add=(x,y)=>rows.push([x,y,Math.sin(x),Math.cos(x),Math.atan2(y,x),Math.sqrt(Math.abs(x)),Math.pow(Math.abs(x),y),Math.tanh(x),Math.exp(x),Math.expm1(x),Math.log(Math.abs(x)),Math.log1p(x)]);
for(const x of [-Infinity,-0,0,1e-300,-1e-300,0.5,1,2,Math.PI,Infinity]){
  for(const y of [-1,-0,0,0.5,2,Infinity])add(x,y);
}
for(let i=0;i<25000;i++)add((rand()-0.5)*[0.01,1,10,1000,1e7][i%5],(rand()-0.5)*5);
const data=Buffer.alloc(rows.length*96);
rows.forEach((row,i)=>row.forEach((n,j)=>data.writeDoubleLE(n,i*96+j*8)));
fs.writeFileSync(output,data);
