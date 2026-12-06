let frameClockOrigin=null,frameClockValue=0n;
function frameClockReset(){frameClockOrigin=null;frameClockValue=0n;}
function frameClockBegin(now=performance.now()){
 if(frameClockOrigin===null)frameClockOrigin=now;
 const value=BigInt(Math.max(0,Math.floor((now-frameClockOrigin)*1000))),limit=(1n<<64n)-1n;
 const bounded=value>limit?limit:value;if(bounded>frameClockValue)frameClockValue=bounded;
}
let eventBytes=new Uint8Array();
// The guest sees only these typed imports, never JavaScript objects or browser APIs.
let recordedControls=[],recordedReady=false,recordedMusicStatus='stopped',recordedActiveGeneration=null;
let compressedAssetClass=null;
let savePending=null;
let instance, manifest, assets, roms, save, state=0n, commands=[], background=null, unlocks=[],saveDirty=false,saveBudget=0,images=new Map(),imageBudget=0,audioSamples=[],audioChannels=1,shaderCount=0;
function imageCommand(x,y,w,h,pw,ph,pixels,kind='image'){if(commands.length>=1024||!finite(x,y,w,h)||w<0||h<0||!Number.isInteger(pw)||!Number.isInteger(ph)||pw<1||ph<1||pw>512||ph>512||pixels.length!==pw*ph*4||imageBudget+pixels.length>frameImageLimit)return -1;imageBudget+=pixels.length;return command([kind,x,y,w,h,pw,ph,pixels.slice()]);}
// Encoded plans refer to package storage; only decoded resident images spend
// this cache allowance. Per-frame copies spend their separate selected bound.
let imageCacheLimit=33554432;
let imageSources=new Map(),imageCacheBytes=0,imageDecoder=null,imageValidator=null;
let frameImageLimit=8388608,encodedAssetLimit=33554432;
function preparedImage(name){
 const cached=images.get(name);
 if(cached){images.delete(name);images.set(name,cached);return cached;}
 const source=imageSources.get(name);if(!source)return null;
 const required=source.width*source.height*4;
 while(imageCacheBytes+required>imageCacheLimit){
  const oldest=images.keys().next().value,old=images.get(oldest);
  if(!old)throw Error('Invalid image cache accounting');
  imageCacheBytes-=old.pixels.length;images.delete(oldest);
 }
 const image=source.rgba===undefined?imageDecoder(source.encoded):{width:source.width,height:source.height,pixels:decode(source.rgba),precise:true};
 if(!image||image.width!==source.width||image.height!==source.height||image.pixels.length!==required)throw Error('Invalid packaged image');
 images.set(name,image);imageCacheBytes+=required;return image;
}
async function prepareImages(precise={},exactNames=[]){
 if(!precise||typeof precise!=='object'||Array.isArray(precise)||!Array.isArray(exactNames)||exactNames.length+Object.keys(precise).length>Math.min(10000,assets.size))throw Error('Invalid packaged image plan');
 let encodedTotal=assets.encodedBytes??[...assets.values()].reduce((n,value)=>n+value.length,0);
 for(const raw of Object.values(precise)){if(!raw||typeof raw.rgba!=='string'||raw.rgba.length%2)throw Error('Invalid precise image');encodedTotal+=raw.rgba.length/2;if(encodedTotal>encodedAssetLimit)throw Error('Packaged images exceed the selected export allowance');}
 if(encodedTotal>encodedAssetLimit)throw Error('Packaged assets exceed the selected export allowance');
 images=new Map();imageSources=new Map();imageCacheBytes=0;
 const exact=new Set(exactNames);
 if(exact.size!==exactNames.length)throw Error('Repeated exact packaged image');
 const decoder=exact.size?(await import("./png-exact.js")):null;
 imageDecoder=decoder?.decodeExactPNGSync??null;imageValidator=decoder?.validateExactPNG??null;
 for(const name of [...exact,...Object.keys(precise)]){
  if(typeof name!=='string'||!validAssetPath(name)||!name.toLowerCase().endsWith('.png')||!assets.has(name)||exact.has(name)&&Object.hasOwn(precise,name))throw Error('Invalid packaged image path');
  const encoded=assets.get(name);
  if(!(encoded instanceof Uint8Array)||encoded.length<33||encoded.length>2097152||![137,80,78,71,13,10,26,10].every((byte,index)=>encoded[index]===byte))throw Error('Invalid packaged image bytes');
  const header=new DataView(encoded.buffer,encoded.byteOffset,encoded.byteLength),width=header.getUint32(16),height=header.getUint32(20);
  if(width<1||height<1||width>512||height>512)throw Error('Invalid packaged image dimensions');
  if(exact.has(name)){if(!imageValidator(encoded))throw Error('Unsupported exact packaged PNG');imageSources.set(name,{width,height,encoded});}
  else{
   const raw=precise[name];
   if(!raw||raw.width!==width||raw.height!==height||typeof raw.rgba!=='string'||raw.rgba.length!==width*height*8||!/^[a-f0-9]*$/.test(raw.rgba))throw Error('Invalid precise image');
   imageSources.set(name,{width,height,rgba:raw.rgba});
  }
  // Validate every encoded plan, but bound startup pixel decoding to the cache
  // allowance. Cold plans remain available for checked, synchronous loading.
  if(imageCacheBytes+width*height*4<=imageCacheLimit)preparedImage(name);
 }
}
function assetImageCommand(pointer,length,x,y,w,h,kind='image'){
 const name=assetName(pointer,length),source=images.get(name)??imageSources.get(name);
 if(!source||commands.length>=1024||!finite(x,y,w,h)||w<0||h<0||imageBudget+source.width*source.height*4>frameImageLimit)return -1;
 const image=preparedImage(name);
 if(!image||kind==='straight-linear-image'&&!image.precise)return -1;
 return imageCommand(x,y,w,h,image.width,image.height,image.pixels,kind);
}
function validAssetPath(name){
 if(!name||new TextEncoder().encode(name).length>1024||name.split('/').length>32||name.startsWith('/')||/[\\:<>"|?*\x00-\x1f\x7f-\x9f]/.test(name))return false;
 return name.split('/').every(part=>{
  if(!part||new TextEncoder().encode(part).length>255||/[. ]$/.test(part))return false;
  const base=part.split('.')[0].replace(/ +$/,'').toUpperCase();
  return !/^(CON|PRN|AUX|NUL|CONIN\$|CONOUT\$|COM[1-9¹²³]|LPT[1-9¹²³])$/.test(base);
 });
}
function assetName(pointer,length){const value=bytes(pointer,length,1024);if(!value||!length)return null;let name;try{name=new TextDecoder('utf-8',{fatal:true}).decode(value);}catch{return null;}return validAssetPath(name)?name:null;}
function range(pointer,length,max=65536){return Number.isInteger(pointer)&&Number.isInteger(length)&&pointer>=0&&length>=0&&length<=max&&instance?.exports.memory&&pointer+length<=instance.exports.memory.buffer.byteLength;}
function bytes(pointer,length,max){if(!range(pointer,length,max))return null;return new Uint8Array(instance.exports.memory.buffer,pointer,length);}
function read(source,offset,pointer,length){if(compressedAssetClass&&source instanceof compressedAssetClass){if(offset<0||offset>source.length||!range(pointer,length))return -1;return source.borrow(decoded=>read(decoded,offset,pointer,length));}if(!source||offset<0||offset>source.length||!range(pointer,length))return -1;const part=source.subarray(offset,offset+length);bytes(pointer,part.length).set(part);return part.length;}
function finite(...values){return values.every(Number.isFinite)&&values.every(v=>Math.abs(v)<=16384);}
function command(value){if(commands.length>=1024)return -1;commands.push(value);return 0;}
function takeEvents(capacity){if(!manifest.permissions.input||!Number.isInteger(capacity)||capacity<=0||capacity>32768||capacity%16)return null;const result=eventBytes.slice(0,capacity);eventBytes=eventBytes.slice(result.length);return result;}
function encodeEvents(events){
 if(!Array.isArray(events)||events.length>2048)return new Uint8Array();
 const output=new Uint8Array(events.length*16),view=new DataView(output.buffer);
 for(let i=0;i<events.length;i++){
  const event=events[i];if(!Array.isArray(event)||event.length!==4)return new Uint8Array();
  const [kind,x,y,code]=event;if(!Number.isInteger(kind)||!Number.isInteger(code)||code<0||code>0xffffffff||!Number.isFinite(x)||!Number.isFinite(y))return new Uint8Array();
  const valid=(kind===0||kind===8)?x===0&&y===0&&code===0:kind===1?x>=0&&x<=640&&y>=0&&y<=480&&code<=31:(kind===2||kind===3)?x>=0&&x<=640&&y>=0&&y<=480&&[1,2,4,8,16].includes(code):kind===4?Math.abs(x)<=4096&&Math.abs(y)<=4096&&code<=2:kind===5?x===0&&y===0&&(code&~0x101ff)===0&&(code&65535)>0&&(code&65535)<512:kind===6?x===0&&y===0&&code>0&&code<512:kind===7?x===0&&y===0&&code>0&&code<=0x10ffff&&(code<0xd800||code>0xdfff):(kind===9||kind===10)?x===0&&y===0&&(kind===9||code<0x80000000)&&((code&0x40000000)?(code&~0xc00001ff)===0&&(code&511)!==0:(code&0x7fffffff)>0&&(code&0x7fffffff)<=0x10ffff&&((code&0x7fffffff)<0xd800||(code&0x7fffffff)>0xdfff)):false;
  if(!valid)return new Uint8Array();view.setUint32(i*16,kind,true);view.setFloat32(i*16+4,x,true);view.setFloat32(i*16+8,y,true);view.setUint32(i*16+12,code,true);
 }return output;
}
// Transactional commands for the player's own window; no DOM/device handles.
function homepageURL(value){
 if(typeof value!=='string'||new TextEncoder().encode(value).length>2048||/[\s\u0000-\u001f\u007f-\u009f]/.test(value))return null;
 try{const url=new URL(value),host=url.hostname.toLowerCase().replace(/\.+$/,'');
  if(!host||url.username||url.password)return null;
  const onion=host.endsWith('.onion');if(onion&&!/^[a-z2-7]{56}$/.test(host.slice(0,-6).split('.').at(-1)))return null;
  return (url.protocol==='https:'||onion&&url.protocol==='http:')?value:null;
 }catch{return null;}
}
let homepageEpoch=0;
function defaultWindow(){return {visible:true,confined:false,fullscreen_toggle:false,closed:false,homepage_request:0,homepage_epoch:homepageEpoch,vsync:null,presentation:null};}
let windowCurrent=defaultWindow(),windowPrevious=defaultWindow(),windowStaged=defaultWindow(),windowGesture=false;
let windowObserved=0;
function windowObserve(fullscreen){windowObserved=typeof fullscreen==='boolean'?(fullscreen?3:1):0;}
function windowObservation(){return manifest.permissions.input&&!windowCurrent.closed?windowObserved:0;}
function windowBegin(gesture){windowPrevious={...windowCurrent};windowStaged={...windowCurrent};windowGesture=gesture;}
function windowRequest(operation,value){
 if(!Number.isInteger(operation)||!Number.isInteger(value))return 0;
 if(operation===9||operation===11)return 0; // Browser has no desktop presentation preference.
 if((operation===10&&(value===0||value===1))||(operation===12&&(value===0||value===1||value===2)))return 0;
 if(!manifest.permissions.input||windowStaged.closed)return 0;
 if(operation===0&&(value===0||value===1))windowStaged.visible=value===1;
 else if(operation===1&&(value===0||value===1))windowStaged.confined=value===1;
 else if(operation===2&&value===0&&windowGesture)windowStaged.fullscreen_toggle=!windowStaged.fullscreen_toggle;
 else if(operation===3&&value===0&&windowGesture)windowStaged.closed=true;
 else if(operation===4&&value===0&&windowGesture&&homepageURL(manifest.homepage)&&windowStaged.homepage_request===windowPrevious.homepage_request&&windowStaged.homepage_request<4294967295)windowStaged.homepage_request++;
 else return 0;return 1;
}
function windowFinish(success){windowCurrent=success?{...windowStaged}:{...windowPrevious};windowGesture=false;return {...windowCurrent};}
let windowSerial=0,windowPending=null;
function windowPrepare(){
 if(windowPending||windowSerial===4294967295)throw Error('Window commit unavailable');
 windowPending={epoch:homepageEpoch,serial:++windowSerial};windowGesture=false;
 return {...windowStaged};
}
function windowCommit(reply){
 if(!windowPending||typeof reply.success!=='boolean'||reply.epoch!==windowPending.epoch||reply.serial!==windowPending.serial)return false;
 recordedControls=[];recordedReady=false;recordedActiveGeneration=null;windowFinish(reply.success);windowPending=null;
 fileTickFinish(reply.success&&!windowCurrent.closed);return true;
}


// Player-selected file service; no worker filesystem or DOM access.
let fileEntry=null,fileNext=1,fileGeneration=0,fileGesture=false;
function fileNameAllowed(name,policy){if(typeof name!=='string'||!name||new TextEncoder().encode(name).length>255||/[. ]$/.test(name)||/[<>:"/\\|?*\x00-\x1f\x7f-\x9f]/.test(name))return false;const stem=name.split('.')[0].replace(/ +$/,'').toUpperCase();if(/^(CON|PRN|AUX|NUL|CONIN\$|CONOUT\$|COM[1-9¹²³]|LPT[1-9¹²³])$/.test(stem))return false;const split=name.lastIndexOf('.');return split>=0&&policy.extensions.includes(name.slice(split+1).toLowerCase());}
function filePolicy(index){
 const policies=manifest.permissions.files??[];if(!Array.isArray(policies)||policies.length>32||!Number.isInteger(index)||index<0||index>=policies.length)return null;
 const ids=new Set();for(const p of policies){
  if(!p||Object.keys(p).some(key=>!['id','title','extensions','max_bytes','read','write'].includes(key))||typeof p.id!=='string'||!/^[A-Za-z0-9_-]{1,64}$/.test(p.id)||ids.has(p.id)||typeof p.title!=='string'||!p.title.trim()||new TextEncoder().encode(p.title).length>128||/[\x00-\x1f\x7f-\x9f]/.test(p.title)||(!p.read&&!p.write)||(p.read!==undefined&&typeof p.read!=='boolean')||(p.write!==undefined&&typeof p.write!=='boolean')||!Number.isSafeInteger(p.max_bytes)||p.max_bytes<1||p.max_bytes>67108864||(p.write&&p.max_bytes>1048576)||!Array.isArray(p.extensions)||!p.extensions.length||p.extensions.length>8||p.extensions.some(e=>typeof e!=='string'||!/^[a-z0-9]{1,16}$/.test(e))||new Set(p.extensions).size!==p.extensions.length)return null;
  ids.add(p.id);
 }return policies[index];
}
function fileCall(operation,request,capacity){
 if(!Number.isInteger(operation)||operation<0||operation>5||!Number.isInteger(capacity)||capacity<0||capacity>65536||request.length>1048840)return null;
 const view=new DataView(request.buffer,request.byteOffset,request.byteLength),number=at=>at+4<=request.length?view.getUint32(at,true):null;
 if(operation<=1){
  if(!manifest.permissions.input||!fileGesture||fileEntry||capacity<4||fileNext>=0xffffffff)return null;const index=number(0),policy=filePolicy(index);if(!policy)return null;
  let name='',payload=new Uint8Array();
  if(operation===0){if(request.length!==4||!policy.read)return null;}else{
   const length=number(4);if(!policy.write||length===null||length>256||8+length>request.length)return null;
   try{name=new TextDecoder('utf-8',{fatal:true}).decode(request.subarray(8,8+length));}catch{return null;}
   payload=request.slice(8+length);if(!fileNameAllowed(name,policy)||payload.length>1048576||payload.length>policy.max_bytes)return null;
  }
  fileEntry={handle:fileNext++,generation:fileGeneration,index,policy,operation,name,bytes:payload,staged:true,status:1};fileGesture=false;const result=new Uint8Array(4);new DataView(result.buffer).setUint32(0,fileEntry.handle,true);return result;
 }
 const entry=fileEntry;if(!entry||number(0)!==entry.handle)return null;
 if(operation===2&&request.length===4&&capacity>=12){const result=new Uint8Array(12),v=new DataView(result.buffer);v.setUint32(0,entry.status,true);v.setUint32(4,entry.status===2?entry.bytes.length:0,true);v.setUint32(8,entry.status===2?new TextEncoder().encode(entry.name).length:0,true);return result;}
 if(operation===3&&request.length===4&&entry.status===2){const name=new TextEncoder().encode(entry.name);return capacity>=name.length?name:null;}
 if(operation===4&&request.length===8&&entry.status===2){const offset=number(4);return offset<=entry.bytes.length?entry.bytes.slice(offset,offset+capacity):null;}
 if(operation===5&&request.length===4&&capacity===0&&entry.status!==1){fileEntry=null;return new Uint8Array();}return null;
}
function fileResult(data){const entry=fileEntry;if(!entry||entry.status!==1||entry.staged||data.handle!==entry.handle||data.generation!==entry.generation)return;
 if(data.status===4||data.status===5){entry.status=data.status;return;}
 if(entry.operation===1&&data.status===3){entry.status=3;entry.bytes=new Uint8Array();return;}
 if(entry.operation===0&&data.status===2&&data.bytes instanceof Uint8Array&&data.bytes.length<=entry.policy.max_bytes&&data.bytes.length<=67108864&&fileNameAllowed(data.name,entry.policy)){entry.name=data.name;entry.bytes=data.bytes;entry.status=2;return;}entry.status=5;
}
function fileTickBegin(input=0){fileGesture=false;if(manifest.permissions.input){fileGesture=(input&0x000f00ff)!==0;const v=new DataView(eventBytes.buffer,eventBytes.byteOffset,eventBytes.byteLength);for(let at=0;at<eventBytes.length;at+=16){const kind=v.getUint32(at,true),code=v.getUint32(at+12,true);if(kind===2||(kind===5&&!(code&65536))||(kind===9&&!(code&0x80000000)))fileGesture=true;}}}
function fileTickFinish(success){fileGesture=false;if(fileEntry?.staged){if(!success){fileEntry=null;return;}fileEntry.staged=false;postMessage({type:'file-request',epoch:homepageEpoch,handle:fileEntry.handle,generation:fileEntry.generation,index:fileEntry.index,operation:fileEntry.operation,name:fileEntry.name,bytes:fileEntry.operation===1?fileEntry.bytes:new Uint8Array()});}}

function recordedBegin(snapshot){
 recordedControls=[];recordedReady=snapshot?.ready===true&&manifest.permissions.audio===true;
 recordedMusicStatus=['loading','playing','paused','ended','failed','stopped'].includes(snapshot?.musicStatus)?snapshot.musicStatus:'stopped';
 recordedActiveGeneration=recordedReady&&['loading','playing','paused'].includes(recordedMusicStatus)&&Number.isSafeInteger(snapshot?.generation)&&snapshot.generation>0?snapshot.generation:null;
}
function recordedCall(operation,pointer,length,value){
 if(!recordedReady||!Number.isInteger(operation)||!Number.isInteger(value)||value<0||value>4294967295)return 0;
 const music=operation>=4,share=music?manifest.limits.music_memory_bytes:manifest.limits.effects_memory_bytes;
 if(!Number.isSafeInteger(share)||share<65536)return 0;
 if(operation===8||operation===9)return length===0&&value===0&&recordedMusicStatus===(operation===8?'ended':'failed')?1:0;
 if(operation<0||operation>7||recordedControls.length>=32)return 0;
 let path='';
 if(operation===0||operation===4){
  const name=assetName(pointer,length);if(name===null||value!==0||!assets.has(name))return 0;
  // Keep the package-owned key, rather than accumulating copied guest strings.
  for(const key of assets.keys())if(key===name){path=key;break;}
 }else if(length!==0||((operation===1||operation===5)&&value>128)||((operation===2||operation===6)&&value>1)||((operation===3||operation===7)&&value!==0))return 0;
 recordedControls.push([operation,path,value]);return 1;
}
function audioSubmit(pointer,count,channels){
 if(manifest.limits?.effects_memory_bytes!==undefined||manifest.limits?.music_memory_bytes!==undefined)return -1;
 if(!manifest.permissions.audio||!Number.isInteger(count)||count<0||count>1600||count%channels||audioSamples.length+count>1600||(audioSamples.length&&audioChannels!==channels))return -1;
 const samples=bytes(pointer,count*2,3200);if(!samples)return -1;
 if(count){audioChannels=channels;const view=new DataView(samples.buffer,samples.byteOffset,samples.byteLength);for(let i=0;i<count;i++)audioSamples.push(view.getInt16(i*2,true));}return 0;
}
const api={
 window_control:windowRequest,
 window_state:windowObservation,
 window_size:()=>0,
 file_call:(operation,pointer,length,output,capacity)=>{const request=bytes(pointer,length,1048840),out=bytes(output,capacity,65536);if(!request||!out)return -1;const reply=fileCall(operation,request.slice(),capacity);if(!reply)return -1;out.set(reply);return reply.length;},
 input_events:(pointer,capacity)=>{const output=bytes(pointer,capacity,32768);if(!output)return -1;const events=takeEvents(capacity);if(!events)return -1;output.set(events);return events.length;},
 frame_time_us:()=>frameClockValue,
 random_u64:()=>{const words=new Uint32Array(2);crypto.getRandomValues(words);return BigInt(words[0])|(BigInt(words[1])<<32n);},
 asset_read:(p,n,offset,out,length)=>{const name=assetName(p,n);return name===null?-1:read(assets.get(name),offset,out,length);},
 rom_count:()=>roms.length,rom_size:()=>roms[0]?.length??-1,rom_size_at:index=>roms[index]?.length??-1,
 rom_read:(offset,out,length)=>read(roms[0],offset,out,length),rom_read_at:(index,offset,out,length)=>read(roms[index],offset,out,length),
 save_size:()=>manifest.permissions.save?save.length:-1,
 save_read:(offset,out,length)=>manifest.permissions.save?read(save,offset,out,length):-1,
 save_chunk:(offset,total,pointer,length)=>{
  const data=bytes(pointer,length,65536);
  if(!manifest.permissions.save||!data||!Number.isInteger(offset)||offset<0||!Number.isInteger(total)||total<0||total>1048576||offset+length>total||(length===0&&total!==0)||saveBudget+length>1048576){savePending=null;return -1;}
  if(offset===0)savePending={total,used:0,bytes:new Uint8Array(total)};
  if(!savePending||savePending.total!==total||savePending.used!==offset){savePending=null;return -1;}
  saveBudget+=length;savePending.bytes.set(data,offset);savePending.used+=length;
  if(savePending.used===total){save=savePending.bytes;savePending=null;saveDirty=true;}
  return 0;
 },
 save_write:(pointer,length)=>{const data=bytes(pointer,length,1048576);if(!manifest.permissions.save||!data)return -1;if(saveBudget+length>1048576)return -1;saveBudget+=length;savePending=null;save=data.slice();saveDirty=true;return 0;},
 draw_clear:rgba=>{background=rgba>>>0;commands=[];return 0;},
 draw_clip:(x,y,w,h)=>[x,y,w,h].every(Number.isFinite)&&x>=0&&y>=0&&w>=0&&h>=0&&x+w<=640&&y+h<=480?command(['clip',x,y,w,h]):-1,
 draw_clip_reset:()=>command(['clip-reset']),
 draw_rect:(x,y,w,h,rgba)=>finite(x,y,w,h)&&w>=0&&h>=0?command(['rect',x,y,w,h,rgba>>>0]):-1,
 draw_circle:(x,y,r,rgba)=>finite(x,y,r)&&r>=0?command(['circle',x,y,r,rgba>>>0]):-1,
 draw_image:(x,y,w,h,pw,ph,pointer,length)=>{const pixels=bytes(pointer,length,1048576);return pixels?imageCommand(x,y,w,h,pw,ph,pixels):-1;},
 draw_image_linear:(x,y,w,h,pw,ph,pointer,length)=>{const pixels=bytes(pointer,length,1048576);return pixels?imageCommand(x,y,w,h,pw,ph,pixels,'linear-image'):-1;},
 draw_asset_image:(pointer,length,x,y,w,h)=>assetImageCommand(pointer,length,x,y,w,h,'image'),
 draw_asset_image_linear:(pointer,length,x,y,w,h)=>assetImageCommand(pointer,length,x,y,w,h,'linear-image'),
 draw_asset_image_linear_straight:(pointer,length,x,y,w,h)=>assetImageCommand(pointer,length,x,y,w,h,'straight-linear-image'),
 draw_shader:index=>Number.isInteger(index)&&index>=0&&index<shaderCount?command(['shader',index]):-1,
 draw_shader_asset_image:(index,pointer,length)=>{const name=assetName(pointer,length),source=images.get(name)??imageSources.get(name);if(!Number.isInteger(index)||index<0||index>=shaderCount||!source||imageBudget+source.width*source.height*4>frameImageLimit||commands.length>=1024)return -1;const image=preparedImage(name);imageBudget+=image.pixels.length;return command(['shader-image',index,image.width,image.height,image.pixels.slice()]);},
 draw_shader_image:(index,pw,ph,pointer,length)=>{const pixels=bytes(pointer,length,1048576);if(!Number.isInteger(index)||index<0||index>=shaderCount||!pixels||!Number.isInteger(pw)||!Number.isInteger(ph)||pw<1||ph<1||pw>512||ph>512||length!==pw*ph*4||imageBudget+length>frameImageLimit)return -1;imageBudget+=length;return command(['shader-image',index,pw,ph,pixels.slice()]);},
 effect_call:recordedCall,
 audio_submit:(pointer,count)=>audioSubmit(pointer,count,1),
 audio_submit_stereo:(pointer,count)=>audioSubmit(pointer,count,2),
 achievement_unlock:index=>{const item=manifest.achievements?.[index];if(!item||unlocks.length>=1024)return 0;unlocks.push(item.id);return 1;}
};
function decode(hex){if(typeof hex!=='string'||hex.length%2||!/^[a-f0-9]*$/.test(hex))throw Error('Invalid packaged bytes');const out=new Uint8Array(hex.length/2);for(let i=0;i<out.length;i++){const a=hex.charCodeAt(i*2),b=hex.charCodeAt(i*2+1);out[i]=((a<=57?a-48:a-87)<<4)|(b<=57?b-48:b-87);}return out;}
onmessage=async ({data})=>{try{
 if(data.type==='file-result'){fileResult(data);return;}
 if(data.type==='window-commit'){windowCommit(data);return;}
 if(data.type==='start'){
  homepageEpoch=0;windowSerial=0;windowPending=null;
  recordedBegin(null);frameClockReset();windowObserve(null);
  fileEntry=null;fileNext=1;fileGeneration++;fileGesture=false;windowCurrent=defaultWindow();windowPrevious=defaultWindow();windowStaged=defaultWindow();
  shaderCount=data.shaderCount||0;manifest=data.manifest;assets=null;compressedAssetClass=null;roms=data.roms.map(value=>new Uint8Array(value));save=new Uint8Array(data.save);state=0n;
  const assetModule=await import('./asset-store.js'),resources=assetModule.renderResources(manifest);frameImageLimit=resources.frameBytes;imageCacheLimit=resources.cacheBytes;encodedAssetLimit=resources.assetBytes;assets=new assetModule.PackageAssets(data.assets,manifest);if(assets.scratchBytes!==(data.asset_scratch_bytes??0))throw Error('Invalid asset scratch allowance');compressedAssetClass=assetModule.CompressedAsset;
  await prepareImages(data.precise_images??{},data.exact_png_images??[]);
  const module=await WebAssembly.compile(data.wasm);
  const namespace=manifest.runtime_profile==='component-v1'?'gamepkg:engine/host@0.1.0':'gamepkg',imports=manifest.runtime_profile==='component-v1'?canonical:api;
  for(const item of WebAssembly.Module.imports(module))if(item.module!==namespace||item.kind!=='function'||!Object.hasOwn(imports,item.name))throw Error('Forbidden host import');
  instance=await WebAssembly.instantiate(module,{[namespace]:imports});
  if(typeof instance.exports[manifest.runtime_profile==='component-v1'?'tick':'gamepkg_tick']!=='function')throw Error('Missing game entry');
  postMessage({type:'ready'});
 }else if(data.type==='restart'){
  if(!Number.isInteger(data.homepageEpoch)||data.homepageEpoch!==homepageEpoch+1||data.homepageEpoch>4294967295)throw Error('Invalid restart generation');
  if(data.save!==undefined){if(!(data.save instanceof Uint8Array)||data.save.length>1048576)throw Error('Invalid restart save');save=data.save.slice();}
  homepageEpoch=data.homepageEpoch;windowSerial=0;windowPending=null;
  recordedBegin(null);frameClockReset();windowObserve(null);
  eventBytes=new Uint8Array();state=0n;fileEntry=null;fileGeneration++;fileGesture=false;windowCurrent=defaultWindow();windowPrevious=defaultWindow();windowStaged=defaultWindow();
  postMessage({type:'restarted',epoch:homepageEpoch});
 }else if(data.type==='tick'){
  if(windowPending)throw Error('Previous window frame was not acknowledged');
  recordedBegin(data.recordedAudio);frameClockBegin();windowObserve(data.fullscreen);
  eventBytes=manifest.permissions.input?encodeEvents(data.events??[]):new Uint8Array();
  commands=[];background=null;unlocks=[];saveDirty=false;saveBudget=0;savePending=null;imageBudget=0;audioSamples=[];audioChannels=1;fileTickBegin(data.input);windowBegin(fileGesture);
  state=instance.exports[manifest.runtime_profile==='component-v1'?'tick':'gamepkg_tick'](manifest.permissions.input?data.input:0,state);
  if(instance.exports.memory&&instance.exports.memory.buffer.byteLength>manifest.limits.hard_memory_bytes)throw Error('Memory limit exceeded');
  const windowState=windowPrepare();
  if(saveDirty)postMessage({type:'save',epoch:homepageEpoch,serial:windowSerial,bytes:save});
  postMessage({type:'frame',epoch:homepageEpoch,serial:windowSerial,commands,background,state:String(state),unlocks,audio:audioSamples,audioChannels,recordedControls,recordedActiveGeneration,window:windowState});
 }
}catch(error){recordedControls=[];recordedReady=false;recordedActiveGeneration=null;audioSamples=[];audioChannels=1;windowFinish(false);windowPending=null;fileTickFinish(false);postMessage({type:'error',error:String(error)});}};

// Canonical list results are allocated in guest memory through its bounded
// allocator. Guest bindings copy and free these results immediately.
function optionSize(pointer,size){if(!range(pointer,8)||pointer%4)throw Error('Invalid result pointer');const view=new DataView(instance.exports.memory.buffer);view.setUint32(pointer,size<0?0:1,true);view.setUint32(pointer+4,size<0?0:size,true);}
function optionBytes(pointer,source,offset,length){
 if(!range(pointer,12)||pointer%4)throw Error('Invalid result pointer');
 if(compressedAssetClass&&source instanceof compressedAssetClass&&Number.isInteger(offset)&&offset>=0&&offset<=source.length&&Number.isInteger(length)&&length>=0&&length<=65536)return source.borrow(decoded=>optionBytes(pointer,decoded,offset,length));
 let part=null,address=0;
 if(source&&Number.isInteger(offset)&&offset>=0&&offset<=source.length&&Number.isInteger(length)&&length>=0&&length<=65536){part=source.subarray(offset,offset+length);if(part.length){address=instance.exports.cabi_realloc(0,0,1,part.length)>>>0;if(!range(address,part.length))throw Error('Invalid allocation');bytes(address,part.length).set(part);}}
 const view=new DataView(instance.exports.memory.buffer);view.setUint32(pointer,part?1:0,true);view.setUint32(pointer+4,address,true);view.setUint32(pointer+8,part?.length??0,true);
}
const canonical={
 'window-control':windowRequest,
 'window-state':windowObservation,
 'window-size':()=>0,
 'file-call':(operation,pointer,length,capacity,result)=>{if(!range(result,12)||result%4)throw Error('Invalid result pointer');const request=bytes(pointer,length,1048840);let reply=null;if(request&&Number.isInteger(capacity)&&capacity>=0&&capacity<=65536)reply=fileCall(operation,request.slice(),capacity);let address=0;if(reply?.length){address=instance.exports.cabi_realloc(0,0,1,reply.length)>>>0;if(!range(address,reply.length))throw Error('Invalid allocation');bytes(address,reply.length).set(reply);}const v=new DataView(instance.exports.memory.buffer);v.setInt32(result,reply?reply.length:-1,true);v.setUint32(result+4,address,true);v.setUint32(result+8,reply?.length??0,true);},
 'input-events':(capacity,pointer)=>{if(!range(pointer,12)||pointer%4)throw Error('Invalid result pointer');const events=takeEvents(capacity);optionBytes(pointer,events,0,events?.length??0);},
 'frame-time-us':api.frame_time_us,
 'random-u64':api.random_u64,
 'rom-count':api.rom_count,
 'rom-size':pointer=>optionSize(pointer,api.rom_size()),
 'rom-size-at':(index,pointer)=>optionSize(pointer,api.rom_size_at(index)),
 'rom-read':(offset,length,pointer)=>optionBytes(pointer,roms[0],offset,length),
 'rom-read-at':(index,offset,length,pointer)=>optionBytes(pointer,roms[index],offset,length),
 'save-size':pointer=>optionSize(pointer,api.save_size()),
 'save-read':(offset,length,pointer)=>optionBytes(pointer,manifest.permissions.save?save:null,offset,length),
 'save-chunk':(offset,total,pointer,length)=>api.save_chunk(offset,total,pointer,length)===0?1:0,
 'save-write':(pointer,length)=>api.save_write(pointer,length)===0?1:0,
 'asset-read':(pointer,length,offset,count,result)=>{const name=assetName(pointer,length);optionBytes(result,name===null?null:assets.get(name),offset,count);},
 'achievement-unlock':api.achievement_unlock,
 'draw-clear':rgba=>api.draw_clear(rgba)===0?1:0,
 'draw-clip':(...args)=>api.draw_clip(...args)===0?1:0,
 'draw-clip-reset':()=>api.draw_clip_reset()===0?1:0,
 'draw-rect':(...args)=>api.draw_rect(...args)===0?1:0,
 'draw-circle':(...args)=>api.draw_circle(...args)===0?1:0,
 'draw-image':(...args)=>api.draw_image(...args)===0?1:0,
 'draw-image-linear':(...args)=>api.draw_image_linear(...args)===0?1:0,
 'draw-asset-image':(...args)=>api.draw_asset_image(...args)===0?1:0,
 'draw-asset-image-linear':(...args)=>api.draw_asset_image_linear(...args)===0?1:0,
 'draw-asset-image-linear-straight':(...args)=>api.draw_asset_image_linear_straight(...args)===0?1:0,
 'effect-call':(...args)=>api.effect_call(...args),
 'audio-submit':(...args)=>api.audio_submit(...args)===0?1:0,
 'audio-submit-stereo':(...args)=>api.audio_submit_stereo(...args)===0?1:0,
 'draw-shader':index=>api.draw_shader(index)===0?1:0,
 'draw-shader-asset-image':(...args)=>api.draw_shader_asset_image(...args)===0?1:0,
 'draw-shader-image':(...args)=>api.draw_shader_image(...args)===0?1:0
};
