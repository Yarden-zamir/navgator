import { defineApp, site, subscribe } from "kitshn";

/** The card of this app. */
const CARD = "app-navgator-1287426166-prod";

/** bigMac. GitHub often has no free Mac, so the builds run here, in the fence of scripts/mac-build.sh. */
const MAC = "16df8b55-565f-4078-b55a-fc626dbade30";

/**
 * A busy Mac is no reason for GitHub. A run first waits in the line of kitshn, where it holds nothing (`startTimeout`).
 * Then the script waits up to 2 hours for other builds, but only 5 minutes for busy processors, and gives the build
 * itself 45 minutes, or 90 on a busy Mac. So `timeout` only ends a script that is stuck. A Mac that is offline when the event comes gives the run to GitHub at once.
 */
const PATIENT = { startTimeout: "2h", timeout: "4h" } as const;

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
        ...PATIENT,
        concurrency: { mode: "cancel-previous", key: "pr", perMachine: 1 },
        fallback: "ci.yml",
      }),
      // `release` goes on from here.
      main: subscribe({
        on: "github.pushed",
        where: { match: { branch: "main" } },
        runOn: MAC,
        run: "scripts/mac-build.sh checks",
        ...PATIENT,
        concurrency: { mode: "cancel-previous", key: "branch", perMachine: 1 },
        fallback: "ci.yml",
        notify: "on-fail",
      }),
      // A commit that passed becomes a version with its tag, also when GitHub did the checks. release.yml also needs
      // the browser build of ci.yml, which starts it again when it ends later than this.
      release: subscribe({
        on: "job.ended",
        where: { match: { state: "succeeded", name: "main" } },
        run: {
          op: "github.dispatch",
          input: { cardId: CARD, workflow: "release.yml", inputs: { sha: "{event.sha}" } },
        },
      }),
      // kitshn makes the release of the tag. It becomes the latest one once both files are there. The pattern cannot say
      // "numbers", so the script and the workflow refuse a tag such as v1.2.3-rc.1 before anything goes up.
      mac_app: subscribe({
        on: "github.tagged",
        where: { match: { tag: "v*.*.*" } },
        runOn: MAC,
        run: "scripts/mac-build.sh release",
        files: ["dist/navgator-macos-aarch64.tar.gz", "dist/Navgator-macos-aarch64.zip"],
        prerelease: false,
        ...PATIENT,
        fallback: "release-mac.yml",
        notify: "on-fail",
      }),
      notes: subscribe({
        on: "job.ended",
        where: { match: { state: "succeeded", name: "mac_app" } },
        run: {
          op: "github.dispatch",
          input: { cardId: CARD, workflow: "release-notes.yml", inputs: { tag: "{event.tag}" } },
        },
      }),
    },
  }),
);
