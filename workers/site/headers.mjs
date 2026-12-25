// Every response's headers: written to _headers for the static files, and
// set by the Worker on what it answers itself. Nothing is loaded from another
// origin, nothing inline runs or styles
export const CSP = [
  "default-src 'none'",
  "script-src 'self'",
  "style-src 'self'",
  "img-src 'self'",
  "font-src 'self'",
  // the status page asks the controller how the services are
  "connect-src 'self' https://controller.commonty.org",
  "base-uri 'none'",
  "form-action 'self'",
  "frame-ancestors 'none'",
].join("; ");

export const SECURITY = {
  "Content-Security-Policy": CSP,
  "X-Content-Type-Options": "nosniff",
  "Referrer-Policy": "no-referrer",
  "Cross-Origin-Opener-Policy": "same-origin",
  "Cross-Origin-Resource-Policy": "same-origin",
  "Permissions-Policy": "camera=(), microphone=(), geolocation=(), interest-cohort=()",
  "Strict-Transport-Security": "max-age=31536000",
};

// the _headers file: every path, then the fingerprinted assets kept for good
export function headersFile() {
  const all = Object.entries(SECURITY).map(([k, v]) => `  ${k}: ${v}`).join("\n");
  return `/*\n${all}\n/assets/*\n  Cache-Control: public, max-age=31536000, immutable\n`;
}
