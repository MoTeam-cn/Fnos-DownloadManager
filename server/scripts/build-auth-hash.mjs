// Generates server/assets/modl-auth-hash.js: a small stack-VM whose bytecode implements
// the client side of the MODL-AUTH-V1 signature, served by the backend at /api/hash.js.
// Run: node server/scripts/build-auth-hash.mjs
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const outFile = path.resolve(here, '../assets/modl-auth-hash.js');

const shaSource = String.raw`
function _u(s){return new TextEncoder().encode(String(s));}
function _hex(a){var s="";for(var i=0;i<a.length;i++){var h=a[i].toString(16);s+=(h.length<2?"0":"")+h;}return s;}
function _h2b(h){var a=new Uint8Array(h.length/2);for(var i=0;i<a.length;i++)a[i]=parseInt(h.slice(i*2,i*2+2),16);return a;}
function _rb(x,n){return (x>>>n)|(x<<(32-n));}
var _K=[0x428a2f98,0x71374491,0xb5c0fbcf,0xe9b5dba5,0x3956c25b,0x59f111f1,0x923f82a4,0xab1c5ed5,0xd807aa98,0x12835b01,0x243185be,0x550c7dc3,0x72be5d74,0x80deb1fe,0x9bdc06a7,0xc19bf174,0xe49b69c1,0xefbe4786,0x0fc19dc6,0x240ca1cc,0x2de92c6f,0x4a7484aa,0x5cb0a9dc,0x76f988da,0x983e5152,0xa831c66d,0xb00327c8,0xbf597fc7,0xc6e00bf3,0xd5a79147,0x06ca6351,0x14292967,0x27b70a85,0x2e1b2138,0x4d2c6dfc,0x53380d13,0x650a7354,0x766a0abb,0x81c2c92e,0x92722c85,0xa2bfe8a1,0xa81a664b,0xc24b8b70,0xc76c51a3,0xd192e819,0xd6990624,0xf40e3585,0x106aa070,0x19a4c116,0x1e376c08,0x2748774c,0x34b0bcb5,0x391c0cb3,0x4ed8aa4a,0x5b9cca4f,0x682e6ff3,0x748f82ee,0x78a5636f,0x84c87814,0x8cc70208,0x90befffa,0xa4506ceb,0xbef9a3f7,0xc67178f2];
function _shaB(bytes){
  var l=bytes.length, bitLen=l*8, total=((l+9+63)>>6)<<6;
  var padded=new Uint8Array(total);padded.set(bytes);padded[l]=0x80;
  var dv=new DataView(padded.buffer);dv.setUint32(total-8,Math.floor(bitLen/0x100000000));dv.setUint32(total-4,bitLen>>>0);
  var H=[0x6a09e667,0xbb67ae85,0x3c6ef372,0xa54ff53a,0x510e527f,0x9b05688c,0x1f83d9ab,0x5be0cd19],w=new Uint32Array(64);
  for(var off=0;off<total;off+=64){
    for(var i=0;i<16;i++)w[i]=dv.getUint32(off+i*4,false);
    for(i=16;i<64;i++){var s0=_rb(w[i-15],7)^_rb(w[i-15],18)^(w[i-15]>>>3);var s1=_rb(w[i-2],17)^_rb(w[i-2],19)^(w[i-2]>>>10);w[i]=(w[i-16]+s0+w[i-7]+s1)|0;}
    var a=H[0],b=H[1],c=H[2],d=H[3],e=H[4],f=H[5],g=H[6],h=H[7];
    for(i=0;i<64;i++){var S1=_rb(e,6)^_rb(e,11)^_rb(e,25);var ch=(e&f)^(~e&g);var t1=(h+S1+ch+_K[i]+w[i])|0;var S0=_rb(a,2)^_rb(a,13)^_rb(a,22);var maj=(a&b)^(a&c)^(b&c);var t2=(S0+maj)|0;h=g;g=f;f=e;e=(d+t1)|0;d=c;c=b;b=a;a=(t1+t2)|0;}
    H[0]=(H[0]+a)|0;H[1]=(H[1]+b)|0;H[2]=(H[2]+c)|0;H[3]=(H[3]+d)|0;H[4]=(H[4]+e)|0;H[5]=(H[5]+f)|0;H[6]=(H[6]+g)|0;H[7]=(H[7]+h)|0;
  }
  var out="";for(i=0;i<8;i++)out+=(H[i]>>>0).toString(16).padStart(8,"0");return out;
}
function _shaHex(s){return _shaB(_u(s));}
function _hmacHex(key,msg){
  var k=_u(key);if(k.length>64)k=_h2b(_shaB(k));
  var ip=new Uint8Array(64),op=new Uint8Array(64);for(var i=0;i<64;i++){var v=i<k.length?k[i]:0;ip[i]=0x36^v;op[i]=0x5c^v;}
  var m=_u(msg),ii=new Uint8Array(64+m.length);ii.set(ip);ii.set(m,64);var oh=_h2b(_shaB(ii));
  var oo=new Uint8Array(96);oo.set(op);oo.set(oh,64);return _shaB(oo);
}
function _up(s){return String(s).toUpperCase();}
`;

const strings = ['MODL-AUTH-KEY-V1:', 'MODL-AUTH-V1\n', '\n'];
const bytes = [];
const OP = { STR: 0, ARG: 1, CONCAT: 2, CALL: 3, RET: 4 };
function str(s) { let i = strings.indexOf(s); if (i < 0) { i = strings.length; strings.push(s); } bytes.push(OP.STR, i); }
function arg(i) { bytes.push(OP.ARG, i); }
function cat(n) { bytes.push(OP.CONCAT, n); }
function call(fn, n) { bytes.push(OP.CALL, fn, n); }

str('MODL-AUTH-KEY-V1:'); arg(0); cat(2); call(0, 1);
str('MODL-AUTH-V1\n'); arg(1); call(2, 1);
str('\n'); arg(2); str('\n'); arg(3); str('\n'); arg(4); str('\n'); arg(5); str('\n'); arg(6);
cat(12); call(1, 2); bytes.push(OP.RET);

const KEY = 0x5b;
function enc(arr) { return arr.map((v, i) => v ^ ((KEY + i * 37) & 255)); }
const tableBytes = [...Buffer.from(strings.join('\u0000'), 'utf8')];
const encTable = enc(tableBytes);
const encProgram = enc(bytes);

const generated = [
  '(function(){',
  'if (window.__MODL_HASH__) return;',
  'var _k=' + KEY + ';',
  'var _t=' + JSON.stringify(encTable) + ';',
  'var _b=' + JSON.stringify(encProgram) + ';',
  'function _x(a){var r=[],i;for(i=0;i<a.length;i++)r.push(a[i]^((_k+i*37)&255));return r;}',
  'var _tbl=String.fromCharCode.apply(null,_x(_t)).split("\u0000");',
  'var _p=_x(_b),_pc=0,_st=[];',
  shaSource,
  'function _nonce(){var a=new Uint8Array(16);if(typeof crypto!=="undefined"&&crypto.getRandomValues){crypto.getRandomValues(a);}else{for(var i=0;i<16;i++)a[i]=(Math.random()*256)|0;}return _hex(a);}',
  'var _H=[_shaHex,_hmacHex,_up];',
  'function _run(args){_st=[];_pc=0;for(;;){var op=_p[_pc++];if(op===0){_st.push(_tbl[_p[_pc++]]);}else if(op===1){_st.push(args[_p[_pc++]]);}else if(op===2){var n=_p[_pc++];_st.push(_st.splice(_st.length-n,n).join(""));}else if(op===3){var fn=_H[_p[_pc++]],n2=_p[_pc++];_st.push(fn.apply(null,_st.splice(_st.length-n2,n2)));}else if(op===4){return _st.pop();}else{throw new Error("bad op");}}}',
  'function _sign(token,method,path,query,body,timeOverride,nonceOverride){var time=String(timeOverride===undefined?Math.floor(Date.now()/1000):timeOverride);var nonce=nonceOverride||_nonce();var digest=(body===null||body===undefined)?"-":_shaHex(String(body));var sig=_run([String(token),String(method||"GET"),String(path||""),String(query||""),digest,time,nonce]);return {time:time,nonce:nonce,sign:sig};}',
  'window.__MODL_HASH__={sign:_sign,v:"m1"};',
  '})();',
].join('\n');

const generatedText = generated.replace(/\u0000/g, '\\u0000');
fs.writeFileSync(outFile, generatedText + '\n', 'utf8');
const canonical = 'MODL-AUTH-V1\nPOST\n/api/tasks/uri\nx=1\n' + (await (async () => { const { createHash } = await import('node:crypto'); return createHash('sha256').update('{}').digest('hex'); })()) + '\n1700000000\n0123456789abcdef0123456789abcdef';
const { createHash, createHmac } = await import('node:crypto');
const key = createHash('sha256').update('MODL-AUTH-KEY-V1:test-access-token').digest('hex');
console.log('golden_signature=' + createHmac('sha256', key).update(canonical).digest('hex'));
console.log('wrote ' + outFile + ' (' + generatedText.length + ' bytes)');