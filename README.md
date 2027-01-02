[![Trakkin](https://raw.githubusercontent.com/trakkin/trakkin-design/main/packages/brand/assets/banner.png)](https://github.com/trakkin/trakkin)

<p align="center"><strong>Put your media tracking on autopilot.</strong></p>

<p align="center">
  <a href="https://github.com/trakkin/trakkin/actions/workflows/ci.yaml"><img src="https://img.shields.io/github/actions/workflow/status/trakkin/trakkin/ci.yaml?branch=main&label=CI&logo=githubactions&logoColor=white" alt="CI status"></a>
  <a href="https://github.com/trakkin/trakkin/blob/main/LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-40562b" alt="Apache 2.0 license"></a>
  <a href="https://trakkin.dev/"><img src="https://img.shields.io/badge/docs-trakkin.dev-40562b?logo=readthedocs&logoColor=white" alt="Documentation"></a>
</p>

<p align="center">
  <a href="https://github.com/trakkin/trakkin/releases"><img src="https://img.shields.io/github/v/release/trakkin/trakkin?logo=github" alt="Latest release"></a>
  <a href="https://github.com/trakkin/trakkin/pkgs/container/trakkin"><img src="https://ghcr-badge.eliasbenb.dev/shield/trakkin/trakkin/trakkin?stat=pulls&label=ghcr+pulls&logo=github" alt="GHCR pulls"></a>
  <a href="https://github.com/trakkin/trakkin/pkgs/container/trakkin"><img src="https://ghcr-badge.eliasbenb.dev/shield/trakkin/trakkin/trakkin?stat=size&tag=main&arch=amd64&label=image+size" alt="Compressed image size for AMD64"></a>
  <a href="https://github.com/trakkin/trakkin/pkgs/container/trakkin"><img src="https://ghcr-badge.eliasbenb.dev/shield/trakkin/trakkin/trakkin?stat=architectures&tag=main&label=architectures" alt="Supported image architectures"></a>
  <a href="https://mappings.trakkin.dev/video"><img src="https://img.shields.io/badge/dynamic/json?url=https%3A%2F%2Fmappings.trakkin.dev%2Fvideo%2Fapi%2Fsources&query=%24.mappings&label=video+mappings" alt="Video mapping count"></a>
  <a href="https://mappings.trakkin.dev/print"><img src="https://img.shields.io/badge/dynamic/json?url=https%3A%2F%2Fmappings.trakkin.dev%2Fprint%2Fapi%2Fsources&query=%24.mappings&label=print+mappings" alt="Print mapping count"></a>
</p>

<p align="center">
  <a href="https://trakkin.dev/providers/anilist/" title="AniList"><img src="https://raw.githubusercontent.com/trakkin/trakkin-design/main/.github/providers/anilist.png" width="32" alt="AniList"></a> &nbsp;
  <a href="https://trakkin.dev/providers/emby/" title="Emby"><img src="https://raw.githubusercontent.com/trakkin/trakkin-design/main/.github/providers/emby.png" width="32" alt="Emby"></a> &nbsp;
  <a href="https://trakkin.dev/providers/jellyfin/" title="Jellyfin"><img src="https://raw.githubusercontent.com/trakkin/trakkin-design/main/.github/providers/jellyfin.png" width="32" alt="Jellyfin"></a> &nbsp;
  <a href="https://trakkin.dev/providers/myanimelist/" title="MyAnimeList"><img src="https://raw.githubusercontent.com/trakkin/trakkin-design/main/.github/providers/myanimelist.png" width="32" alt="MyAnimeList"></a> &nbsp;
  <a href="https://trakkin.dev/providers/plex/" title="Plex"><img src="https://raw.githubusercontent.com/trakkin/trakkin-design/main/.github/providers/plex.png" width="32" alt="Plex"></a> &nbsp;
  <a href="https://trakkin.dev/providers/simkl/" title="Simkl"><img src="https://raw.githubusercontent.com/trakkin/trakkin-design/main/.github/providers/simkl.png" width="32" alt="Simkl"></a>
</p>

<p align="center">
  <a href="https://trakkin.dev/user-guide/getting-started/installation/">Installation</a> &middot;
  <a href="https://trakkin.dev/user-guide/getting-started/first-synchronization/">Your first sync</a> &middot;
  <a href="https://trakkin.dev/mappings/">Mappings</a> &middot;
  <a href="https://github.com/trakkin/trakkin/discussions">Discussions</a>
</p>

Trakkin is a self-hosted app that keeps your media libraries in sync. A single sync policy can send progress from several media servers to all your tracking accounts. You can sync ratings and history in a different direction or leave them out entirely.

You can add support for a new service without changing Trakkin itself. Each provider runs as a separate program, so you can build one with the [Rust SDK](docs/developer-guide/provider-sdk/index.mdx) or implement the [gRPC protocol](docs/developer-guide/provider-sdk/protocol.mdx) in another language.

Trakkin's open-source mapping databases cover millions of catalog entries. They help Trakkin match individual episodes and chapters across services, even when the numbering differs. You can suggest a missing match or correct an existing one in the [print](https://mappings.trakkin.dev/print) or [video](https://mappings.trakkin.dev/video) database.
