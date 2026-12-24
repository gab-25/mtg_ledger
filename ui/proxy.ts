// Vite tests this against req.url, query string included: `/launch?ticket=...` must match.
export const PROXY_PATTERN = "^/(api|launch|media)([/?]|$)";
