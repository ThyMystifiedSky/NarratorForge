# Running the server on Unraid

> **Not yet tested.** The container image has not been run on Unraid, or anywhere: Docker is
> not installed where NarratorForge is developed. Report what fails on GitHub.

The container is a headless NarratorForge **server**: the library, the jobs, the database and
the web UI. It has no Python workers or models, so voice work runs on a **GPU node**: a
computer with an NVIDIA card, such as a gaming PC, that connects to the server
([using another computer's GPU](getting-started.md#using-another-computers-gpu)).

## Install from Community Applications

1. In Unraid, open **Apps** and search for NarratorForge.
2. Check the folders:
   - **App data** (`/mnt/user/appdata/narratorforge`): the database, generated audio,
     datasets, trained voices and exports.
   - **Audiobooks and ebooks**: the folder the web UI imports from, mounted read-only at
     `/library`. To import from several shares, add more paths with container paths
     inside `/library`, such as `/library/ebooks`.
3. Leave **API token** empty to have one made, or enter one of at least 24 characters.
4. Apply, then open the container's log. On first start it prints the token. The token is
   also kept in `api-token` in the app data folder.
5. Open the web UI and sign in with the token.

Files belong to user 99 and group 100 (`nobody:users`); change **PUID** and **PGID** under
the advanced settings if your shares use others.

## Build it yourself

With the repository checked out on the server:

```
docker compose -f deploy/compose.yaml up -d --build
```

Edit the two folders in `deploy/compose.yaml` first. An API token can go in `deploy/.env` as
`NARRATORFORGE_API_TOKEN=...`; without one, the container makes one as above.

## Add the gaming PC

On the server, open **Hardware → GPU nodes**, add the gaming PC and copy its token. On the
gaming PC, in the NarratorForge desktop app, choose **Lend this GPU** from the notification-area
menu and enter `http://<unraid address>:7878` and the token. The gaming PC needs a normal
install of the same version as the server: run `Start NarratorForge.cmd` there once, which sets
up the environments and the trainer, and download VoxCPM2 and Whisper on its Models page.

## Limits

- Adding library folders from the web UI is turned off when the server listens on the
  network. Mount folders inside `/library` instead.
- There is no TLS. Use a reverse proxy with HTTPS for anything beyond a trusted home
  network; the node then connects with `https://`.
- Nothing runs on the server's own GPU. A server with an NVIDIA card would need the Python
  workers and models in the image, which this one does not have.
