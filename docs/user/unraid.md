# Running the server on Unraid

The container is a headless NarratorForge **server**: the library, the jobs, the database and
the web UI. It has no Python workers or models, so voice work runs on a **GPU node**: a
computer with an NVIDIA card, such as a gaming PC, that connects to the server
([using another computer's GPU](getting-started.md#using-another-computers-gpu)).

The published image has started on Unraid using the XML template. A render using an Unraid
server and a GPU node on a second computer still needs testing.

## Install from the Unraid template

1. Open Unraid's web terminal and download the template into Docker Manager's user templates.

   ```sh
   wget -O /boot/config/plugins/dockerMan/templates-user/my-NarratorForge.xml \
     https://raw.githubusercontent.com/ThyMystifiedSky/NarratorForge/main/templates/narratorforge.xml
   ```

2. Open **Docker → Add Container** and select **NarratorForge** in the **Template** dropdown.
   **Repository** should show `ghcr.io/thymystifiedsky/narratorforge:latest`.
3. Check the folders.
   - **App data** (`/mnt/user/appdata/narratorforge`): the database, generated audio,
     datasets, trained voices and exports.
   - **Audiobooks and ebooks**: the folder the web UI imports from, mounted read-only at
     `/library`. To import from several shares, add more paths with container paths
     inside `/library`, such as `/library/ebooks`.
4. Leave **API token** empty to generate one, or enter one of at least 24 characters.
   Click **Apply**. On first start a generated token appears in the container log and is
   saved in `api-token` in the app data folder.
5. Open the container's **WebUI** and sign in with the token.

Files belong to user 99 and group 100 (`nobody:users`); change **PUID** and **PGID** under
the advanced settings if your shares use others.

## Install from Community Apps when listed

Once NarratorForge appears in **Apps**, choose **Install** and start with the folder
settings above. See the [submission guide](../development/unraid-community-apps.md)
for listing status and maintainer steps.

## Docker Compose

Clone the repository, set the host folders in [deploy/compose.yaml](../../deploy/compose.yaml),
then build and start the server.

```sh
docker compose -f deploy/compose.yaml up -d --build
```

To provide your own API token, set `NARRATORFORGE_API_TOKEN` in the shell running Compose.
For a generated token, check `docker compose -f deploy/compose.yaml logs narratorforge`
after the first start. Open the server at port 7878.

## Add the gaming PC

On the server, open **Hardware → GPU nodes**, add the gaming PC and copy its token. On the
gaming PC, open **Choose where it runs or lend this GPU** from the desktop app's notification-area
menu. Under **Lend this GPU to a server**, enter `http://<unraid-address>:7878` and the node
token. The gaming PC needs the same NarratorForge version as the server. Run
**Start NarratorForge.cmd** there once to set up the environments and trainer, then download
VoxCPM2 and Whisper large-v3 in **Model manager**. Confirm the node is connected under
**Hardware → GPU nodes** before sending a job.

## Limits

- Adding library folders from the web UI is turned off when the server listens on the
  network. Mount folders inside `/library` instead.
- There is no TLS. Use a reverse proxy with HTTPS for anything beyond a trusted home
  network; the node then connects with `https://`.
- Nothing runs on the server's own GPU. A server with an NVIDIA card would need the Python
  workers and models in the image, which this one does not have.
