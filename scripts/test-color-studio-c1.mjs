import assert from 'node:assert/strict';
import fs from 'node:fs';
const root=new URL('../frontend/luma/studio/native-session/',import.meta.url);
const js=fs.readFileSync(new URL('app.js',root),'utf8'),html=fs.readFileSync(new URL('index.html',root),'utf8');
new Function(js);
const ids=[...html.matchAll(/\bid="([^"]+)"/g)].map(m=>m[1]);
assert.equal(new Set(ids).size,ids.length);
for(const m of js.matchAll(/\$\('([^']+)'\)/g))assert.ok(ids.includes(m[1]),m[1]);
const extract=(a,b,ret)=>{const i=js.indexOf(a),j=js.indexOf(b,i);assert.ok(i>=0&&j>i);return new Function(js.slice(i,j)+'return '+ret)()};
const {neutralGrade,blankProgram}=extract('const neutralPrimaries=','function colorItem()','{neutralGrade,blankProgram}');
const g=neutralGrade();g.tint_ppm[0][0]=100;assert.equal(g.tint_ppm[1][0],0);assert.equal(neutralGrade().tint_ppm[0][0],0);assert.equal(blankProgram().nodes.length,0);
const decode=extract('function decodeColorProof(hex)','function drawColorProof()','decodeColorProof');
const p='50360a3120310a3235350aff0080';const image=decode(p);assert.deepEqual([image.w,image.h,...image.rgb],[1,1,255,0,128]);
for(const bad of ['',p+'00',p.slice(0,-2),'GG',p.replace('5036','5035')])assert.throws(()=>decode(bad));
console.log('COLOR_C1_UI_CONTRACT: syntax, unique IDs, proof validation (6 cases), isolated draft values');

const add=extract('function addCurvePoint(q)',"$('gradePointAdd').onclick",'addCurvePoint');
const identity={i:0,neutral:null,scale:1e6,points:[]};
assert.equal(add(identity),true);assert.deepEqual(identity.points,[[0,0],[500000,500000],[1000000,1000000]]);
assert.equal(add(identity),true);assert.ok(identity.points.every(p=>p[0]===p[1]));
const periodic={i:4,neutral:0,scale:1000,points:[[100000,1000],[900000,3000]]};assert.equal(add(periodic),true);assert.deepEqual(periodic.points,[[100000,1000],[500000,2000],[900000,3000]]);
console.log('COLOR_C1_CURVE_INSERT: neutral and periodic interpolation');

const insert=new Function(js.slice(js.indexOf('const neutralPrimaries='),js.indexOf('function colorItem()'))+js.slice(js.indexOf('function insertAutoGrade('),js.indexOf('function protectedHue(hex)'))+'return insertAutoGrade')();
const original={domain:'sdr',nodes:[{op:'visual',input:0,grade:neutralGrade()},{op:'mix',a:0,b:1,weight_ppm:500000}],output:2,lut_cube:null};
const changed=insert(original,{exposure_milli_ev:400});assert.equal(changed.nodes.length,3);assert.equal(changed.nodes[1].input,1);assert.equal(changed.nodes[2].a,1);assert.equal(changed.nodes[2].b,2);assert.equal(changed.output,3);assert.equal(original.nodes.length,2);
const revised=insert(changed,{exposure_milli_ev:600});assert.equal(revised.nodes.length,3);assert.equal(revised.nodes[0].grade.exposure_milli_ev,600);
const a=neutralGrade(),b=neutralGrade();a.primaries.gain_ppm[0]=2000000;assert.equal(b.primaries.gain_ppm[0],1000000);
console.log('COLOR_C2_UI_CONTRACT: source grade graph rewiring, replacement, independent LGGO state');

const hue=extract('function protectedHue(hex)',"$('gradeProtectColor').oninput",'protectedHue');
assert.equal(hue('#ff0000'),0);assert.equal(hue('#00ff00'),120);assert.equal(hue('#0000ff'),240);assert.equal(hue('#808080'),null);
console.log('COLOR_C2_PROTECTED_HUE: primary colors and undefined neutral hue');

const styles=js.slice(js.indexOf('const creativeStyles='),js.indexOf('const creativeParams='));
const validator=new Function(styles+js.slice(js.indexOf('function validateRecipe(p)'),js.indexOf('function loadRecipe(p)'))+'return validateRecipe')();
const recipe={version:1,name:'Editorial cliente',client:'Cliente',style:'cinema',second:'product',mix_ppm:500000,intensity_ppm:800000,depth:10,warmth:-20,color:5,softness:15,preserve_warm_ppm:400000,adaptive:true,palette:[{hue_deg:0,width_deg:25,min_chroma_ppm:20000}]};
assert.deepEqual(validator(JSON.parse(JSON.stringify(recipe))),recipe);
for(const p of [{...recipe,version:2},{...recipe,mix_ppm:1000001},{...recipe,style:'unknown'},{...recipe,palette:Array(9).fill(recipe.palette[0])},{...recipe,palette:[{...recipe.palette[0],width_deg:0}]},{...recipe,name:''},{...recipe,unknown:true}])assert.throws(()=>validator(p));
console.log('COLOR_C3_PROFILE_CONTRACT: roundtrip and 7 rejected malformed profiles');

const decodeMask=extract('function decodeSpatialMask(m)','function drawSpatialMask()','decodeSpatialMask');
assert.deepEqual([...decodeMask({width:3,height:3,runs_hex:'00040000000180000004ffff'})],[0,0,0,0,32768,65535,65535,65535,65535]);
for(const bad of ['000a0000','0004000000050000','00080000','00000000','0009000G'])assert.throws(()=>decodeMask({width:3,height:3,runs_hex:bad}));
const connected=extract('function connectedRegion(','function spatialRemember()','connectedRegion');
const rgb=new Uint8Array(12*12*3);for(let y=2;y<7;y++)for(let x=2;x<7;x++)rgb.fill(180,(y*12+x)*3,(y*12+x)*3+3);
rgb.fill(180,(10*12+10)*3,(10*12+10)*3+3);
const trimap=connected(rgb,12,12,4,4,10);assert.equal(trimap[4*12+4],255);assert.equal(trimap[2*12+2],128);assert.equal(trimap[10*12+10],0);
assert.throws(()=>connected(new Uint8Array(12*12*3),12,12,4,4,10));
console.log('COLOR_C4_UI_CONTRACT: canonical alpha RLE, bounded connected selection and rejection cases');

const graphValid=extract('function validateGraph(p)','function drawProfessionalGraph()','validateGraph');
assert.ok(graphValid({domain:'sdr',nodes:[{op:'visual',input:0},{op:'mix',a:0,b:1,weight_ppm:500000}],output:2}));
assert.equal(graphValid({domain:'sdr',nodes:[{op:'visual',input:1}],output:1}),false);
assert.equal(graphValid({domain:'sdr',nodes:[{op:'mix',a:0,b:0,weight_ppm:1000001}],output:1}),false);
const roi=extract('function patchRegion(','function redrawCal()','patchRegion');
assert.deepEqual(roi(.5,.5,10),{bounds_ppm:[450000,450000,550000,550000]});
assert.deepEqual(roi(0,1,10),{bounds_ppm:[0,950000,50000,1000000]});
const calInsert=new Function(js.slice(js.indexOf('const neutralPrimaries='),js.indexOf('function colorItem()'))+js.slice(js.indexOf('function insertCalibration('),js.indexOf("$('calApply').onclick"))+'return insertCalibration')();
const mat=[[900000,0,0],[0,1100000,0],[0,0,1000000]];
const baseCal={domain:'sdr',nodes:[{op:'visual',input:0,grade:neutralGrade()},{op:'mix',a:0,b:1,weight_ppm:500000}],output:2,lut_cube:null};
const withCal=calInsert(baseCal,mat);assert.equal(withCal.nodes.length,3);assert.equal(withCal.nodes[1].input,1);assert.equal(withCal.nodes[2].b,2);assert.equal(withCal.output,3);assert.equal(baseCal.nodes.length,2);assert.equal(calInsert(withCal,mat).nodes.length,3);
console.log('COLOR_C5_UI_CONTRACT: chart ROI, safe graph topology and calibration replacement');

for(const name of ['cameraShare','cameraRemove','intelligenceRun','temporalRun','spatialPropagate','deliveryColorAudit'])assert.ok(html.includes('id="'+name+'"'));
assert.ok(js.includes("method:'color_intelligence'")&&js.includes("method:'spatial_propagate'")&&js.includes("method:'color_audit_delivery'"));
console.log('COLOR_C6_UI_CONTRACT: production controls and authenticated proposal paths');
