const destinations = new Map([
  ["/agents", "/mcp/"],
  ["/docs", "/manual/"],
  ["/download", "/#download"],
  ["/faq", "/#faq"],
]);

export async function onRequest({ request, next }) {
  const url = new URL(request.url);
  const alias = url.hostname === "www.trykelvin.app" || url.hostname === "trykelvin.pages.dev";
  const path = destinations.get(url.pathname.replace(/\/$/, ""));
  if (!alias && !path) return next();
  if (alias) url.hostname = "trykelvin.app";
  const target = path ? new URL(path, url) : url;
  target.search = url.search;
  return Response.redirect(target.toString(), 301);
}
