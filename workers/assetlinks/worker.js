// commonty.org/.well-known/assetlinks.json and nothing else (the Worker's one
// route): which Android app may use passkeys for commonty.org, by its APK
// key (app/android/assetlinks.json, docs/design/app.md). The rest of
// commonty.org is not this Worker's
const LINKS = `[
  {
    "relation": ["delegate_permission/common.handle_all_urls", "delegate_permission/common.get_login_creds"],
    "target": {
      "namespace": "android_app",
      "package_name": "org.commonty.app",
      "sha256_cert_fingerprints": ["DB:83:0B:89:1A:94:2C:C2:21:92:46:B7:B4:58:B6:C3:ED:DD:39:6C:11:05:85:26:51:C3:08:FD:4A:02:78:93"]
    }
  }
]
`;

export const PATH = "/.well-known/assetlinks.json";
export { LINKS };

export default {
  async fetch(request) {
    const url = new URL(request.url);
    if (url.pathname !== PATH) return new Response("not found\n", { status: 404 });
    if (request.method !== "GET" && request.method !== "HEAD") {
      return new Response("method not allowed\n", { status: 405, headers: { allow: "GET, HEAD" } });
    }
    return new Response(request.method === "HEAD" ? null : LINKS, {
      headers: {
        "content-type": "application/json",
        "cache-control": "public, max-age=3600",
        "x-content-type-options": "nosniff",
      },
    });
  },
};
