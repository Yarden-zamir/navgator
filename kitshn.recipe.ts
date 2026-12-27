import { defineApp, site, subscribe } from "kitshn";

/** bigMac. GitHub often has no free Mac, so the builds run here, in the fence of scripts/mac-build.sh. */
const MAC = "16df8b55-565f-4078-b55a-fc626dbade30";

// The website with the demo. .github/workflows/site.yml builds site/dist and
// deploys it, so the recipe names no build. A change of `subscriptions` also
// counts only after that deploy.
export default defineApp(
  site({
    output: "site/dist",
    hostname: "navgator",
    subscriptions: {
      // Our own pull requests. Those of forks never run on a Mac of ours: ci.yml checks them.
      checks: subscribe({
        on: "github.pr_synced",
        runOn: MAC,
        run: "scripts/mac-build.sh checks",
        timeout: "45m",
        concurrency: { mode: "cancel-previous", key: "pr" },
        fallback: "ci.yml",
      }),
      // Its check "kitshn / main" starts release.yml, which makes the version and its tag.
      main: subscribe({
        on: "github.pushed",
        where: { match: { branch: "main" } },
        runOn: MAC,
        run: "scripts/mac-build.sh checks",
        timeout: "45m",
        concurrency: { mode: "cancel-previous", key: "branch" },
        fallback: "ci.yml",
        notify: "on-fail",
      }),
      // kitshn makes the release of the tag. It becomes the latest one once both files are there.
      mac_app: subscribe({
        on: "github.tagged",
        where: { match: { tag: "v*" } },
        runOn: MAC,
        run: "scripts/mac-build.sh release",
        files: ["dist/navgator-macos-aarch64.tar.gz", "dist/Navgator-macos-aarch64.zip"],
        prerelease: false,
        timeout: "45m",
        fallback: "release-mac.yml",
        notify: "on-fail",
      }),
    },
  }),
);
