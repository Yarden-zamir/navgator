cask "navgator-app" do
  version "{{VERSION}}"
  sha256 "{{SHA256}}"

  url "https://github.com/Yarden-zamir/navgator/releases/download/v#{version}/Navgator-macos-aarch64.zip"
  name "Navgator"
  desc "Everything you can open, one key away"
  homepage "https://github.com/Yarden-zamir/navgator"

  livecheck do
    url :url
    strategy :github_latest
  end

  depends_on arch: :arm64
  depends_on macos: :sonoma

  app "Navgator.app"

  uninstall quit: "com.yarden-zamir.navgator"

  caveats <<~EOS
    Apple did not check this app, so macOS blocks its first start. Allow it in
    System Settings > Privacy & Security, or let your Mac build it instead:
      scripts/install-app.sh, in a checkout of #{homepage}
  EOS
end
