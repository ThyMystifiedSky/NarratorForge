# Running the server on Unraid

> **Not yet tested.** The Dockerfile and compose file have not been built or run: Docker is
> not installed where NarratorForge is developed. Report what fails.

The container is a headless NarratorForge **hub**: the library, the jobs, the database and
the web UI. It has no Python workers or models, so GPU work runs on a **GPU node**: a computer
with an NVIDIA card, such as a gaming PC, that connects to the hub
([using another computer's GPU](getting-started.md#using-another-computers-gpu)).

## Build and start

On the Unraid box, with the repository checked out:

1. Create `deploy/.env` with an API token of at least 24 characters. It protects the web
   UI and API, which listen on the network:

   ```
   NARRATORFORGE_API_TOKEN=<a long random string>
   ```

2. Edit `deploy/compose.yaml` if your folders differ:
   - `/mnt/user/appdata/narratorforge` holds the database, generated audio and exports. It
     must be writable by user 99, group 100 (Unraid's `nobody:users`).
   - `/mnt/user/media/audiobooks` is mounted read-only at `/library`, the folder the web
     UI may import from.

3. Build and start:

   ```
   docker compose -f deploy/compose.yaml up -d --build
   ```

4. Open `http://<unraid address>:7878` and sign in with the token.

## Add the gaming PC

On the hub, open **Hardware → GPU nodes**, add the gaming PC and copy its token. On the
gaming PC, in the NarratorForge desktop app, choose **Lend this GPU** from the notification-area
menu and enter `http://<unraid address>:7878` and the token. The gaming PC needs a normal
install of the same version as the hub: run `Start NarratorForge.cmd` there once, which sets
up the environments and the trainer, and download VoxCPM2 and Whisper on its Models page.

## Limits

- Adding library folders from the web UI is turned off when the server listens on the
  network. Mount folders at `/library`, or add more `--library-root` arguments to the
  command.
- There is no TLS. Use a reverse proxy with HTTPS for anything beyond a trusted home
  network; the node then connects with `https://`.
- Nothing runs on the hub's own GPU. A hub with an NVIDIA card would need the Python
  workers and models in the image, which this one does not have.
