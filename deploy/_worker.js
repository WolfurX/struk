// Cloudflare Pages worker in front of the struk origin. Every request goes to the origin with the
// shared key and the caller's address; if the origin is down, GET requests are answered from the
// static snapshot deployed beside this file. ORIGIN and ORIGIN_KEY are Pages secrets.
export default {
  async fetch(request, env) {
    const url = new URL(request.url);
    // Digital Asset Links for the Android app and the terms and privacy pages live beside the snapshot, not on the origin.
    if (url.pathname.startsWith("/.well-known/") || url.pathname === "/terms" || url.pathname === "/privacy") return env.ASSETS.fetch(request);
    const headers = new Headers(request.headers);
    headers.set("x-struk-origin", env.ORIGIN_KEY);
    headers.set("x-struk-client", request.headers.get("cf-connecting-ip") || "");
    const reading = request.method === "GET" || request.method === "HEAD";
    try {
      const response = await fetch(env.ORIGIN + url.pathname + url.search, {
        method: request.method,
        headers,
        body: reading ? undefined : request.body,
        redirect: "manual",
      });
      if (response.status < 500) return response;
    } catch (_) {
      // fall through to the snapshot
    }
    if (reading) return env.ASSETS.fetch(request);
    return new Response("The checker is not reachable right now. The ledger is still readable.", { status: 503 });
  },
};
