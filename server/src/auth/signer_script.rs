//! Per-boot browser signer builder for MODL-ARK-256: a small stack-VM whose bytecode and string
//! table are freshly encrypted on every application start, served under `/preSign/[hash]/[time].js`.
//!
//! The bootstrap `/assets/pre.js` only loads the current boot path. Bytecode opcodes, string order,
//! XOR key and stride all change per boot; the algorithm itself stays identical to the Rust guard.

use rand::rngs::OsRng;
use rand::RngCore;

use crate::auth::signature::{body_digest, KEY_PREFIX, MESSAGE_PREFIX};

const NL: &str = "\n";
const OP_STR: usize = 0;
const OP_ARG: usize = 1;
const OP_CONCAT: usize = 2;
const OP_CALL: usize = 3;
const OP_RET: usize = 4;

/// One startup instance of the browser signer. Kept in AppState for the process lifetime.
#[derive(Clone)]
pub struct SignerBundle {
    pub script: String,
    pub hash: String,
    pub time: i64,
    pub pre_js: String,
}

impl SignerBundle {
    pub fn generate(started_at_unix: i64) -> Self {
        let mut seed = [0u8; 32];
        OsRng.fill_bytes(&mut seed);
        let xor_key = 1 + (seed[0] % 255);
        let stride = 1 + 2 * (seed[1] % 127);

        // Random opcode values (a permutation of 0..4 XOR a per-boot mask) keep every boot unique.
        let mut op_order = [0usize, 1, 2, 3, 4];
        for i in (1..5).rev() {
            let j = (seed[3 + i] as usize) % (i + 1);
            op_order.swap(i, j);
        }
        let mut op_codes = [0u8; 5];
        for (index, code) in op_codes.iter_mut().enumerate() {
            *code = (op_order[index] as u8) ^ seed[2];
        }

        // Randomize the order of the literal strings referenced by the bytecode.
        let base_strings = [KEY_PREFIX, MESSAGE_PREFIX, NL];
        let mut string_order = [0usize, 1, 2];
        for i in (1..3).rev() {
            let j = (seed[8 + i] as usize) % (i + 1);
            string_order.swap(i, j);
        }
        let strings: Vec<&str> = string_order
            .iter()
            .map(|&original| base_strings[original])
            .collect();
        let str_index = |original: usize| -> u8 {
            string_order
                .iter()
                .position(|&value| value == original)
                .unwrap() as u8
        };

        let mut program = Vec::new();
        emit(&mut program, &op_codes, OP_ARG, 0); // token
        emit2(&mut program, &op_codes, OP_CALL, 1, 1); // key bytes = _kdf(token)
        emit(&mut program, &op_codes, OP_STR, str_index(1)); // MODL-AUTH-V1\n
        emit(&mut program, &op_codes, OP_ARG, 1);
        emit2(&mut program, &op_codes, OP_CALL, 3, 1); // _up(method)
                                                       // NL path NL query NL digest NL time NL nonce (10 values, joined with prefix+method).
        let newline = str_index(2);
        emit(&mut program, &op_codes, OP_STR, newline);
        emit(&mut program, &op_codes, OP_ARG, 2);
        emit(&mut program, &op_codes, OP_STR, newline);
        emit(&mut program, &op_codes, OP_ARG, 3);
        emit(&mut program, &op_codes, OP_STR, newline);
        emit(&mut program, &op_codes, OP_ARG, 4);
        emit(&mut program, &op_codes, OP_STR, newline);
        emit(&mut program, &op_codes, OP_ARG, 5);
        emit(&mut program, &op_codes, OP_STR, newline);
        emit(&mut program, &op_codes, OP_ARG, 6);
        emit(&mut program, &op_codes, OP_CONCAT, 12);
        emit2(&mut program, &op_codes, OP_CALL, 2, 2); // _mac(keyHex, canonical)
        emit1(&mut program, &op_codes, OP_RET);

        let encoder = |bytes: &[u8]| -> Vec<u8> {
            bytes
                .iter()
                .enumerate()
                .map(|(index, byte)| {
                    byte ^ ((xor_key as usize + index * stride as usize) & 255) as u8
                })
                .collect()
        };
        let encoded_table = encoder(strings.join("\0").as_bytes());
        let encoded_program = encoder(&program);

        let instance = body_digest(&seed[..8])[..16].to_string();
        let number_array = |values: &[u8]| -> String { format!("{:?}", values) };
        let dispatch = format!(
            "function _run(args){{_st=[];_pc=0;for(;;){{var op=_p[_pc++];if(op==={}){{_st.push(_tbl[_p[_pc++]]);}}else if(op==={}){{_st.push(args[_p[_pc++]]);}}else if(op==={}){{var n=_p[_pc++];_st.push(_st.splice(_st.length-n,n).join(\"\"));}}else if(op==={}){{var fn=_H[_p[_pc++]],n2=_p[_pc++];_st.push(fn.apply(null,_st.splice(_st.length-n2,n2)));}}else if(op==={}){{return _st.pop();}}else{{throw new Error(\"bad op\");}}}}}}",
            op_codes[OP_STR], op_codes[OP_ARG], op_codes[OP_CONCAT], op_codes[OP_CALL], op_codes[OP_RET]
        );

        let mut script = String::new();
        script.push_str(&format!(
            "// MODL-ARK-256 boot signer; boot={started_at_unix} instance={instance}\n"
        ));
        script.push_str("(function(){\n");
        script.push_str("if (window.__MODL_HASH__) return;\n");
        script.push_str(&format!("var _k={xor_key};var _s={stride};\n"));
        script.push_str(&format!("var _t={};\n", number_array(&encoded_table)));
        script.push_str(&format!("var _b={};\n", number_array(&encoded_program)));
        script.push_str("function _x(a){var r=[],i;for(i=0;i<a.length;i++)r.push(a[i]^((_k+i*_s)&255));return r;}\n");
        script.push_str(
            "var _tbl=String.fromCharCode.apply(null,_x(_t)).split(String.fromCharCode(0));\n",
        );
        script.push_str("var _p=_x(_b),_pc=0,_st=[];\n");
        script.push_str(SIGNER_HOST_JS);
        script.push_str("var _H=[_bd,_kdf,_mac,_up];\n");
        script.push_str(&dispatch);
        script.push_str("\nfunction _sign(token,method,path,query,body,timeOverride,nonceOverride){var time=String(timeOverride===undefined?Math.floor(Date.now()/1000):timeOverride);var nonce=nonceOverride||_nonce();var digest=(body===null||body===undefined)?\"-\":_bd(String(body));var sig=_run([String(token),String(method||\"GET\"),String(path||\"\"),String(query||\"\"),digest,time,nonce]);return {time:time,nonce:nonce,sign:sig};}\n");
        script.push_str(&format!(
            "window.__MODL_HASH__={{sign:_sign,v:\"{instance}\",boot:{started_at_unix}}};\n"
        ));
        script.push_str("})();\n");

        let hash = body_digest(script.as_bytes())[..16].to_string();
        let path = format!("/preSign/{hash}/{started_at_unix}.js");
        let pre_js = PRE_JS_TEMPLATE.replace("__SRC__", &path);
        Self {
            script,
            hash,
            time: started_at_unix,
            pre_js,
        }
    }

    pub fn path(&self) -> String {
        format!("/preSign/{}/{}.js", self.hash, self.time)
    }

    pub fn matches(&self, hash: &str, time_with_js: &str) -> bool {
        let Some(time) = time_with_js.strip_suffix(".js") else {
            return false;
        };
        self.hash == hash && time == self.time.to_string()
    }
}

fn emit(bytes: &mut Vec<u8>, codes: &[u8; 5], op: usize, operand: u8) {
    bytes.push(codes[op]);
    bytes.push(operand);
}

fn emit1(bytes: &mut Vec<u8>, codes: &[u8; 5], op: usize) {
    bytes.push(codes[op]);
}

fn emit2(bytes: &mut Vec<u8>, codes: &[u8; 5], op: usize, first: u8, second: u8) {
    bytes.push(codes[op]);
    bytes.push(first);
    bytes.push(second);
}

const PRE_JS_TEMPLATE: &str = r#"(function(){
  if (window.__MODL_HASH__) { return; }
  if (window.__MODL_SIGN_READY__) { return; }
  window.__MODL_SIGN_READY__ = new Promise(function(resolve,reject){
    var s=document.createElement("script");
    s.src="__SRC__";
    s.async=true;
    s.onload=function(){ if(window.__MODL_HASH__){resolve(window.__MODL_HASH__);} else {reject(new Error("modl signer missing"));} };
    s.onerror=function(){ reject(new Error("modl signer load failed")); };
    (document.head||document.documentElement).appendChild(s);
  });
})();
"#;

/// Host primitives embedded in every boot script. Kept in plain JS because the existing CSP has
/// `script-src 'self'` and forbids eval; program bytes, string table and opcodes are obfuscated.
const SIGNER_HOST_JS: &str = r#"
var _Z=new Uint8Array(32);
function _u(s){return new TextEncoder().encode(String(s));}
function _hex(a){var s="",i,h;for(i=0;i<a.length;i++){h=a[i].toString(16);s+=(h.length<2?"0":"")+h;}return s;}
function _ld(b,o){return (b[o]|(b[o+1]<<8)|(b[o+2]<<16)|(b[o+3]<<24))>>>0;}
function _st32(b,o,v){b[o]=v&255;b[o+1]=(v>>>8)&255;b[o+2]=(v>>>16)&255;b[o+3]=(v>>>24)&255;}
function _rl(x,n){return ((x<<n)|(x>>>(32-n)))>>>0;}
function _q(s,a,b,c,d){s[a]=(s[a]+s[b])>>>0;s[d]=_rl((s[d]^s[a])>>>0,16);s[c]=(s[c]+s[d])>>>0;s[b]=_rl((s[b]^s[c])>>>0,12);s[a]=(s[a]+s[b])>>>0;s[d]=_rl((s[d]^s[a])>>>0,8);s[c]=(s[c]+s[d])>>>0;s[b]=_rl((s[b]^s[c])>>>0,7);}
function _ark(domain,key,msg){var s=new Uint32Array(16),i,r,off,total,pad=new Uint8Array(32),out=new Uint8Array(32);s[0]=0x4d4f444c;s[1]=0x41524b31;s[2]=domain>>>0;s[3]=msg.length>>>0;for(i=0;i<8;i++)s[4+i]=_ld(key,i*4);s[12]=0x53504f4e;s[13]=0x47452d31;s[14]=(_rl(domain,7)^0xa5a5a5a5)>>>0;s[15]=0x524f554e;total=Math.ceil((msg.length+1)/32)*32;pad=new Uint8Array(total);pad.set(msg);pad[msg.length]=0x80;for(off=0;off<total;off+=32){for(i=0;i<8;i++)s[i]=(s[i]^_ld(pad,off+i*4))>>>0;for(r=0;r<10;r++){_q(s,0,4,8,12);_q(s,1,5,9,13);_q(s,2,6,10,14);_q(s,3,7,11,15);_q(s,0,5,10,15);_q(s,1,6,11,12);_q(s,2,7,8,13);_q(s,3,4,9,14);}}for(i=0;i<8;i++)_st32(out,i*4,s[i]);return out;}
function _kdf(token){var label=_u("MODL-AUTH-KEY-V1:"),t=_u(token),m=new Uint8Array(label.length+t.length),key,r;m.set(label);m.set(t,label.length);key=_ark(0x4b444631,_Z,m);for(r=1;r<=4;r++)key=_ark(0x53545231,key,new Uint8Array([r]));return key;}
function _bd(s){return _hex(_ark(0x424f4459,_Z,_u(s)));}
function _mac(key,canon){return _hex(_ark(0x53494731,key,_u(canon)));}
function _up(s){return String(s).toUpperCase();}
function _nonce(){var a=new Uint8Array(16),i;if(typeof crypto!=="undefined"&&crypto.getRandomValues){crypto.getRandomValues(a);}else{for(i=0;i<16;i++)a[i]=(Math.random()*256)|0;}return _hex(a);}
"#;
