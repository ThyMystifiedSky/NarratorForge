# Publishing to Unraid Community Applications

Community Applications (CA) lists apps from GitHub repositories that hold Unraid templates.
This repository is one: `ca_profile.xml` at the root describes it, and
`templates/narratorforge.xml` is the server's container template. Requirements were read from
<https://ca.unraid.net/submit/help> on 2026-12-09. `scripts/check_unraid.py`, part of
`scripts/check.ps1`, checks the parts that can be checked offline.

## What CA needs

- A public repository with an OSI-approved license for its contents. This one is GPL-3.0,
  in `LICENSE.md`.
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
3. **Try it on Unraid** before submitting. Do not paste the template's address into Add
   Container: Unraid treats it as an image name, and `docker run` fails. Download the
   template into Unraid's user templates from the Unraid terminal:

   ```sh
   wget -O /boot/config/plugins/dockerMan/templates-user/my-NarratorForge.xml \
     https://raw.githubusercontent.com/ThyMystifiedSky/NarratorForge/main/templates/narratorforge.xml
   ```

   Then click Add Container on the Docker tab and choose NarratorForge under Template.
4. **Validate and submit** at <https://ca.unraid.net/submit/new>: sign in, add
   `https://github.com/ThyMystifiedSky/NarratorForge`, run Validate and Scan, fix what they
   report, and submit.
5. **Optional:** open a support thread on the Unraid forums and put its address in the
   template's `<Support>` and the profile's `<Forum>`. Until then, support points to
   GitHub issues.

## Keeping it current

- Update `<Changes>` and `<Date>` in the template with each release.
- `<Beta>true</Beta>` marks the app as beta. Remove it once the image has been used on
  Unraid for a while.
- Renaming or moving the template changes its `<TemplateURL>`, which CA uses as the app's
  identity. Avoid it.
