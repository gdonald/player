# TODO

## Faster loads through https://player.gregdonald.com

The public URL reaches the app through nginx on the VPS at 162.0.216.10 and an SSH reverse tunnel from the cluster (`player/player-tunnel`, running on bajor). Measured on 2026-10-23 with `player-client-396a13a0a3ca755_bg.wasm` (968,357 bytes):

| Path                                             | Time per download | Speed          |
|--------------------------------------------------|-------------------|----------------|
| LAN, `https://player.home.gregdonald.com`        | 0.02 to 0.08 s    | 12 to 42 MB/s  |
| Public, `https://player.gregdonald.com`          | 2.8 to 7.2 s      | 134 to 342 KB/s |
| On the VPS, `http://127.0.0.1:3000` (tunnel only) | 2.3 to 3.4 s      | 283 to 423 KB/s |
| Raw SSH upload, Mac to VPS, 20 MB                | 5.3 s             | 3.9 MB/s       |

The tunnel pod retransmitted 6 packets over 3 downloads, about 0.3% of packets. bajor uses cubic congestion control, which cuts its sending rate on each loss and recovers slowly at the 100 ms round trip to the VPS. Back-to-back downloads stayed slow, so TCP ramp-up after an idle connection is not the cause.

The file is served with no `content-encoding` and no `cache-control` header. Compressed sizes: gzip -9 348,201 bytes, brotli -q 11 266,378 bytes.

- [ ] Serve the client build precompressed
  - [ ] Write `.br` and `.gz` copies of each compressible file in `crates/client/dist` (`.wasm`, `.js`, `.css`, `.html`, `.svg`) in the Dockerfile build stage, after `trunk build`
  - [ ] Call `.precompressed_br()` and `.precompressed_gzip()` on the `ServeDir` in `crates/server/src/app.rs`. tower-http 0.6.11 has both under the `fs` feature the server already enables. Leave MP3 streaming in `routes.rs` uncompressed
  - [ ] Specs: a request with `Accept-Encoding: br` for the `.wasm` file gets `content-encoding: br` and the brotli bytes, one with `gzip` gets the gzip bytes, and one with neither gets the original file
  - [ ] Acceptance: `curl -H 'Accept-Encoding: br' https://player.gregdonald.com/<wasm>` reports about 266 KB downloaded with `content-encoding: br`
- [ ] Send `Cache-Control: public, max-age=31536000, immutable` for the hashed files Trunk writes (`player-client-<hash>.js`, `player-client-<hash>_bg.wasm`, and any other hashed asset), and `Cache-Control: no-cache` for `index.html`
  - [ ] Specs for both headers, including `index.html` served as the fallback for a client route
  - [ ] Acceptance: a second load of the page in a browser fetches the `.wasm` file from its cache, shown in the network panel
- [ ] Cache the hashed files in nginx on the VPS with `proxy_cache`, so only the first request after a deploy goes through the tunnel
  - [ ] Acceptance: a second request for the `.wasm` file from another client shows `X-Cache-Status: HIT` and downloads at the VPS's speed, not the tunnel's
- [ ] Try BBR congestion control for the tunnel's connection, which slows down less than cubic after scattered losses
  - [ ] Check whether the `player-tunnel` pod's network namespace takes `net.ipv4.tcp_congestion_control` from bajor or needs its own setting (`cat /proc/sys/net/ipv4/tcp_congestion_control` in the pod reads `cubic` today)
  - [ ] Acceptance: the on-VPS `curl` of the `.wasm` file over `http://127.0.0.1:3000`, run 5 times, is faster than the 283 to 423 KB/s above
