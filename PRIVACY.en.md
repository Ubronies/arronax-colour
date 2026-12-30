# Arronax Colour Privacy Policy

**Effective date: December 30, 2026**

This policy describes how the free Windows desktop application **Arronax Colour** ("the app") handles data. The app is distributed through the public repository [Ubronies/arronax-colour](https://github.com/Ubronies/arronax-colour). [Русская версия](PRIVACY.md).

## Summary

- The app is **local**: no account, sign-up, or login is required.
- The app contains **no telemetry, analytics, advertising, tracking, or cloud sync**, and does not covertly collect information about you.
- Your palettes, images, and settings are **not uploaded** to the developer or third parties. Images and clipboard contents are processed locally on your computer.
- The app accesses the network for an automatic GitHub update check 3 seconds after launch (also available manually), and for actions you initiate: searching reference images, downloading images by URL, and opening links in your browser. Automatic update checks cannot yet be disabled in the UI; do not run the app if you do not want such requests. See details below.
- Data is not sold or shared for advertising or marketing.

## 1. Data stored on your computer

The app creates no accounts and stores only local files on your PC:

| Item | Location | Purpose |
|---|---|---|
| Favorite palettes | `%APPDATA%\ArronaxColour\palettes.json` | Palettes and sets you saved |
| Work collections | `%APPDATA%\ArronaxColour\collections.json` | Names, palettes, material and lighting settings, reference titles, authors, licenses, sources and web links without queries or fragments. No image files. Uninstalling the app keeps this file. |
| Pinterest token (optional) | `%APPDATA%\ArronaxColour\pinterest-token.txt` | Token you entered for the official Pinterest API; stored locally in plain text (unencrypted), masked while typing, and sent only to `api.pinterest.com` in the `Authorization` header. It is not deleted automatically when the app is uninstalled — use "Delete token" or remove the file manually |
| Clipboard diagnostic log | `%LOCALAPPDATA%\ArronaxColour\clipboard.log` | Error text when pasting from the clipboard fails (e.g. formats or names of non-image files found); image contents are not written there |
| Migration/install log | `%LOCALAPPDATA%\ArronaxColour\migration.log` | Error text if automatic migration/installation fails |
| Application files | `%LOCALAPPDATA%\Programs\ArronaxColour\` | Installed program, shortcuts, uninstaller |
| Shortcuts | Start Menu → `Rusty Inc` and optional desktop | Launch and removal |
| Installation record | `HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall` | Apps & Features entry |
| Temporary files | `%TEMP%` | Update installer and backup of the old EXE during update/uninstall |

Exported palettes, saved images, and other files are created only where you choose to save them. The app keeps no history of your actions and does not send these files to the developer.

## 2. Clipboard and file access

The app reads the clipboard only when you act: pressing `Ctrl+V`, dragging and dropping, or using the paste/"Paste image from clipboard" button. Clipboard contents are used to extract colors or add a reference and are not sent to third parties. Image files you open, drop, or save remain on your computer.

## 3. Network requests

The app does not run in the background; network requests happen during the automatic update check after launch and as part of your actions:

1. **Updates (GitHub):** automatically 3 seconds after launch, and when you manually check for or install a new version, the app requests the GitHub API (`api.github.com`) and downloads the installer from `github.com` (redirects to `objects.githubusercontent.com`/`release-assets.githubusercontent.com`). Standard HTTP request data (IP address, headers, User-Agent with app version) is sent; no GitHub account is required. The automatic check cannot be disabled in the UI.
2. **Open search:** the app can send color words and your keywords to the Openverse API (`api.openverse.org`) and its Wikimedia Commons fallback (`commons.wikimedia.org`). For the Dragons and Furry themes, the app sends your search keywords to Furbooru (furbooru.org) and downloads images from furrycdn.org, with a Wikimedia Commons category as a fallback. For the Insects and Marine Animals themes, the app sends your search keywords to api.inaturalist.org and downloads photos from iNaturalist image servers. Color matching runs on your device. It downloads thumbnails and original images from URLs in provider responses, including Wikimedia CDN URLs. No account is needed.
3. **Pinterest API v5:** only if you saved a Pinterest token and clicked "Search Pinterest", the app sends a search request and `Authorization: Bearer …` header to `api.pinterest.com`, then downloads thumbnails/originals from Pinterest CDNs. No Pinterest API requests are made without a saved token.
4. **Image downloads by URL:** if you paste, drop, or open an image URL (including one copied from a browser), the app downloads the file from that site. The server receives standard HTTP request data, including the full URL (possibly with query parameters). Local `file://` paths from HTML/text are not opened automatically.
5. **Opening external links:** "Open source", "Pinterest in browser", and release links open in your default browser. Further interaction with a site is governed by that site's policy and your browser settings.

The app does not use your browser cookies, does not bypass CAPTCHAs or authorization, and does not scrape restricted pages.

## 4. Sharing with third parties

The developer does not receive, store, or sell your palettes, images, tokens, or usage history. Data is shared only with the relevant third-party services to the extent of the HTTP requests described above (GitHub, Openverse, Wikimedia Commons and image sources, Pinterest, sites you open). These services are independent of Arronax Colour and handle data under their own privacy policies and terms.

The app is not intended for children and does not deliberately collect personal data.

## 5. Security and your choices

- You can delete the saved Pinterest token in the app ("Delete token") or remove `%APPDATA%\ArronaxColour\pinterest-token.txt` at any time.
- The Pinterest token is stored locally unencrypted; protect your account and computer, and revoke the token in Pinterest settings if you suspect exposure.
- To delete **all** local Arronax Colour data: uninstall the app via Apps & Features (or `unins000.exe`), then manually remove `%APPDATA%\ArronaxColour` and `%LOCALAPPDATA%\ArronaxColour`, plus any remaining shortcuts. The standard uninstaller keeps favorite palettes in `%APPDATA%\ArronaxColour`, so remove that folder manually for a complete deletion.

## 6. Third-party services and limitation of liability

The app is provided "as is". GitHub, Openverse, Wikimedia Commons, Pinterest, image source sites, and your browser are independent third-party services; the developer does not control their availability, content, or policies and is not responsible for their actions or for data you provide to them through their services. When using images from external sources, observe the licenses and copyrights shown on the source site.

## 7. Changes

The current version of this policy is always available in this file and at the public link in the repository README. Material changes will update the effective date.

## 8. Contact

For privacy or app questions, open an issue in the public repository: [github.com/Ubronies/arronax-colour/issues](https://github.com/Ubronies/arronax-colour/issues). No other contact address is specified in the project.
