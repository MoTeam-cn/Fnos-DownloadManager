//! Backend-generated signer bootstrap: `/api/pre.js` loads `/api/hash.js`, whose VM bytecode
//! implements the browser side of the direct-API signature algorithm. Both are public by design
//! (the script itself is not an authorization secret; it only runs on an already authenticated
//! page and signs with the in-memory access token).

use axum::body::Body;
use axum::http::{header, HeaderValue};
use axum::response::Response;

const PRE_JS: &str = r#"(function(){
  if (window.__MODL_HASH__) { return; }
  if (window.__MODL_SIGN_READY__) { return; }
  window.__MODL_SIGN_READY__ = new Promise(function(resolve,reject){
    var s=document.createElement("script");
    s.src="/api/hash.js?v=1";
    s.async=true;
    s.onload=function(){ if(window.__MODL_HASH__){resolve(window.__MODL_HASH__);} else {reject(new Error("modl signer missing"));} };
    s.onerror=function(){ reject(new Error("modl signer load failed")); };
    (document.head||document.documentElement).appendChild(s);
  });
})();
"#;

const HASH_JS: &str = include_str!("../../assets/modl-auth-hash.js");

pub async fn pre_js() -> Response {
    js_response(PRE_JS)
}

pub async fn hash_js() -> Response {
    js_response(HASH_JS)
}

fn js_response(body: &'static str) -> Response {
    let mut response = Response::new(Body::from(body));
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/javascript; charset=utf-8"),
    );
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}
