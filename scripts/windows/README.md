# Windows native build and packaging

The implementation targets Windows 11 x64. Source changes have not yet been
compiled or exercised on a Windows device; notification consent, Media Foundation
capture, suspension and installer lifecycle require manual acceptance testing.
The current user instruction allows code edits and static review only. None of
the preparation, build, installation or validation commands below was run in
this pass.

## Toolchain and native libraries

Use Visual Studio 2022 C++ x64 build tools, a Windows 11 SDK containing C++/WinRT,
CMake, Rust MSVC, Node.js and pnpm. Run `prepare-native.ps1` explicitly from the
x64 Native Tools shell. It downloads the pinned OpenCV 4.12.0 source, verifies its
SHA-256, builds only CPU face-inference modules, and stages DLLs plus the licensed
MSVC runtime. It neither opens devices nor installs a system service.

After preparing the native libraries, ordinary `pnpm tauri dev` and
`pnpm tauri build` are intended to work without package identity; this workflow
has not been executed or validated. API, mail, speech, input sensing and camera
capture do not depend on notification permission. Notification listening reports
`package_identity_required` in this mode.

## Notification-enabled installer

`package.ps1 -CertificateThumbprint <thumbprint> -Publisher <certificate-subject>`
builds a signed external-location identity package and includes it in the NSIS
installer. Use an existing code-signing certificate in CurrentUser/My whose
subject matches Publisher. The scripts never create or import certificates and
never change the trust store. A recipient must already trust the signing chain.
The installer is per-user; registration failure is reported and leaves the
other ORIS features available. The NSIS executable itself should also be signed
through the release pipeline before public distribution.

The generated identity manifest, executable manifest and signing certificate
must use the same Publisher. Increment the application version for a new identity
package; do not overwrite a registered identity version with different contents.
Repairing the same version re-registers it against the current installation
directory; include consent persistence in installer acceptance checks.

Enable notification listening inside ORIS to request OS consent on the UI thread.
Only currently retained Windows toast notifications can be collected. ORIS does
not read other applications' internal message stores or delete their notifications.

## Manual acceptance after code review

Use a clean Windows 11 x64 VM for install/upgrade/uninstall and missing-WebView2
checks. Test camera denial, disconnected devices, Unicode install paths, lock/
sleep and return, and notification consent/denial/revocation using a test source.
Verify AppInfo source identity as well as message text before considering Windows
notification support validated. Do not use production credentials for acceptance.

References: [notification listener](https://learn.microsoft.com/en-us/windows/apps/develop/notifications/app-notifications/notification-listener),
[external-location identity package](https://learn.microsoft.com/en-us/windows/apps/desktop/modernize/grant-identity-to-nonpackaged-apps),
[Tauri Windows installer](https://tauri.app/distribute/windows-installer/).
