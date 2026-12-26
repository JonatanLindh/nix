fn main() {
    // The Tailwind CLI comes from Nix (nix/package.nix, the devShell): the
    // build has no network to download one.
    topcoat::tailwind::BuildConfig::new()
        .input("styles.css")
        .executable_env("TAILWIND_CLI")
        .render()
        .unwrap();
}
