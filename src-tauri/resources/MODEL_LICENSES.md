# Face models and native libraries

ORIS uses local OpenCV YuNet detection and SFace alignment/embedding inference.
Camera frames remain in memory; only the owner's normalized embedding is stored
in macOS Keychain. A match is a presence convenience signal. It does not provide
spoof resistance, liveness detection, or OS authentication.

Model provenance is pinned to OpenCV Zoo commit
`47534e27c9851bb1128ccc0102f1145e27f23f98`.

| Asset | SHA-256 | Upstream directory license |
| --- | --- | --- |
| `face_detection_yunet_2023mar.onnx` | `8f2383e4dd3cfbb4553ea8718107fc0423210dc964f9f4280604804ed2552fa4` | MIT; copyright 2020 Shiqi Yu |
| `face_recognition_sface_2021dec.onnx` | `0ba9fbfa01b5270c96627c4ef784da859931e02f04419c829e83484087c34e79` | Apache-2.0 |

The hashes match the upstream Git LFS object identifiers, not a model generated
by ORIS. Full upstream license texts are included beside the weights as
`LICENSE-YuNet` and `LICENSE-SFace`. See the official model directories:

- https://github.com/opencv/opencv_zoo/tree/47534e27c9851bb1128ccc0102f1145e27f23f98/models/face_detection_yunet
- https://github.com/opencv/opencv_zoo/tree/47534e27c9851bb1128ccc0102f1145e27f23f98/models/face_recognition_sface

The upstream directory licenses are recorded here without making additional
claims about training-data rights or third-party rights in facial images.

At build time, `scripts/bundle-native.py` verifies the model hashes, copies the
OpenCV Mach-O dependency closure, rewrites external library paths, signs the
copied libraries, and copies each dependency's license files into
`native/licenses/`. `native/manifest.json` records every bundled library's
SHA-256 and the actual minimum macOS version. Builds fail when the chosen
deployment target is lower than any native library's requirement. Users of the
distributed application do not need Homebrew or OpenCV installed.

The currently installed development OpenCV is ARM64 and requires macOS 26.0.
An Intel or older-macOS distribution needs matching OpenCV and dependencies built
for that architecture and deployment target. Release signing/notarization must
sign all nested libraries with the application's Developer ID identity before
signing the enclosing application. The bundling script honors
`APPLE_SIGNING_IDENTITY` for that purpose; without it, build signatures are ad-hoc
and are not notarization.

At the user's request, the development system was repaired on 2026-09-23 by
installing and activating Homebrew `opencv@4` 4.14.0 with matching dependencies.
The previous OpenCV 4.12.0 keg is retained but unlinked. Application builds
never perform this system repair automatically.

As an optional isolated alternative, run `pnpm native:prepare` to build a
project-local, CPU-only OpenCV 4.12.0 from official source. The source commit is
`49486f61fb25722cbcf586b7f4320921d46fb38e`; the official tag archive SHA-256 is
`44c106d5bb47efec04e531fd93008b3fcd1d27138985c5baf4eafac0e1ec9e9d`.
The archive checksum is also recorded by the corresponding Homebrew formula:
https://github.com/Homebrew/homebrew-core/blob/6f4af5cc8f3f19ced663d39ba226676921cfbf8d/Formula/o/opencv.rb

The prepare script stores its source, build tree, install prefix, and manifest
under `.native-build/`. Protobuf is compiled from OpenCV's bundled source;
OpenVINO, OpenBLAS/LAPACK, OpenCL, and optional media backends are disabled.
`build.rs` checks `ORIS_OPENCV_PREFIX` first, then the prepared project cache,
then Homebrew `opencv@4` before an unversioned system prefix. It requires major
version 4 and accepts a system installation only if its entire native dependency
closure resolves for the requested architecture and deployment target. No global
package installation or repair is performed automatically.
