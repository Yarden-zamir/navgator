import { defineApp, site } from "kitshn";

// The website with the demo. .github/workflows/site.yml builds site/dist and
// deploys it, so the recipe names no build.
export default defineApp(site({ output: "site/dist", hostname: "navgator" }));
