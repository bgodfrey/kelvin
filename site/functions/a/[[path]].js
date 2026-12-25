export async function onRequest({ request, params }) {
  const parts = Array.isArray(params.path) ? params.path : [params.path].filter(Boolean);
  const url = new URL(request.url);
  const host = parts[0] === "static" ? "us-assets.i.posthog.com" : "us.i.posthog.com";
  const path = parts[0] === "static" ? "/static/" + parts.slice(1).join("/") : "/" + parts.join("/");
  const target = "https://" + host + path + url.search;
  const headers = new Headers(request.headers);
  headers.delete("cookie");
  headers.set("host", host);
  return fetch(target, { method: request.method, headers, body: ["GET", "HEAD"].includes(request.method) ? undefined : request.body, redirect: "manual" });
}
