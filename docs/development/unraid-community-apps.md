# Publishing to Unraid Community Applications

Community Applications (CA) lists apps from GitHub repositories that hold Unraid templates.
The root `ca_profile.xml` describes this repository, and `templates/narratorforge.xml`
is the server's container template. `scripts/check_unraid.py` checks the repository files
offline as part of the project checks. [Unraid submission help](https://ca.unraid.net/submit/help)

The public image has started on Unraid using the template. The Community Apps listing is
pending submission.

## What CA needs

- A public repository with an OSI-approved license for its contents. This repository's
  GPL-3.0 text is in the root [LICENSE](../../LICENSE).
- `ca_profile.xml` in the root, with a non-empty `<Profile>`.
- One XML template per app, with `<Repository>` naming a public image and `<TemplateURL>`
  its own raw URL on `main`.
- A real icon. The templates use the desktop app's 256-pixel icon.

## Steps

1. **Publish the image.** `.github/workflows/docker.yml` builds the image whenever the
   Dockerfile or `deploy/` changes, and publishes it to
   `ghcr.io/thymystifiedsky/narratorforge` for a version tag such as `v0.1.0`, or when run by
   hand with **publish** ticked. Version tags get `latest`.
2. **Make the package public.** A new GitHub package is private, and Unraid cannot pull a
   private image without credentials. The package belongs to the `ThyMystifiedSky`
   organization, so it is listed under the organization's Packages tab, not a personal
   profile. The organization must first allow public packages: Settings → Packages →
   Package creation → Public. Then open the package, go to Package settings → Change
   visibility, and choose Public.
3. **Try it on Unraid.** Follow the [user template install](../user/unraid.md#install-from-the-unraid-template)
   and verify that the WebUI opens.
4. **Validate and submit.** Sign in at [Submit a repository](https://ca.unraid.net/submit/new)
   and enter `https://github.com/ThyMystifiedSky/NarratorForge` as the repository URL. Run
   **Validate**, then **Scan**. Once the scan passes and detects NarratorForge, submit and
   check [My submissions](https://ca.unraid.net/submissions) for the result.
5. **Optional:** open a support thread on the Unraid forums and put its address in the
   template's `<Support>` and the profile's `<Forum>`. Until then, support points to
   GitHub issues.

## Keeping it current

- Update `<Changes>` and `<Date>` in the template with each release.
- `<Beta>true</Beta>` marks the app as beta. Remove it once the image has been used on
  Unraid for a while.
- Renaming or moving the template changes its `<TemplateURL>`, which CA uses as the app's
  identity. Avoid it.
