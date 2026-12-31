// Browser-side loader for the backend-generated per-boot signer: `/assets/pre.js` injects
// `/preSign/[hash]/[time].js`, whose VM bytecode computes the X-Modl-Sign/Nonce/Time headers
// for every protected direct API call.

export interface ModlSignature {
  time: string;
  nonce: string;
  sign: string;
}

export interface ModlHashSigner {
  sign(token: string, method: string, path: string, query: string, body: string | null, timeOverride?: number | string, nonceOverride?: string): ModlSignature;
}

declare global {
  interface Window {
    __MODL_HASH__?: ModlHashSigner;
    __MODL_SIGN_READY__?: Promise<ModlHashSigner>;
  }
}

let loading: Promise<ModlHashSigner> | null = null;

function loadSigner(): Promise<ModlHashSigner> {
  if (typeof window === 'undefined') return Promise.reject(new Error('signer unavailable outside browser'));
  if (window.__MODL_HASH__) return Promise.resolve(window.__MODL_HASH__);
  if (loading) return loading;
  loading = new Promise<ModlHashSigner>((resolve, reject) => {
    const existing = window.__MODL_SIGN_READY__;
    if (existing) {
      existing.then(resolve, reject);
      return;
    }
    const script = document.createElement('script');
    script.src = '/assets/pre.js';
    script.async = true;
    script.onload = () => {
      const pending = window.__MODL_SIGN_READY__;
      if (pending) pending.then(resolve, reject);
      else if (window.__MODL_HASH__) resolve(window.__MODL_HASH__);
      else reject(new Error('signer bootstrap failed'));
    };
    script.onerror = () => reject(new Error('signer bootstrap failed'));
    document.head.appendChild(script);
  }).catch((error) => {
    loading = null;
    throw error;
  });
  return loading;
}

/// Build exact `X-Modl-Sign` / `X-Modl-Nonce` / `X-Modl-Time` headers for one direct API request.
export async function signedRequestHeaders(
  token: string,
  method: string,
  path: string,
  query: string,
  body: string | null,
): Promise<Record<string, string>> {
  const signer = await loadSigner();
  const signed = signer.sign(token, method.toUpperCase(), path, query, body);
  return {
    'X-Modl-Sign': signed.sign,
    'X-Modl-Nonce': signed.nonce,
    'X-Modl-Time': signed.time,
  };
}
