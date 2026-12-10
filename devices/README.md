# Devices

One folder per device, named by its postmarketOS codename. Each folder has
a `device.json` (status, maintainer, what works) and a README.

<a href="https://cheipstudio-cmyk.github.io/cheip-os/#works"><img src="https://cheipstudio-cmyk.github.io/cheip-os/devices.svg" alt="Cheip OS devices with their status" width="100%"></a>

The list above updates itself from the folders here and from the open pull
requests.

| Status | Meaning |
|---|---|
| in progress | a pull request is open for it |
| testing | merged: its maintainer is working on it |
| ready (official) | install steps tested: it is in the installer and gets the stable updates |

- How a port becomes official: [docs/OFFICIAL-PORTS.md](../docs/OFFICIAL-PORTS.md)
- How to port: [docs/PORTING.md](../docs/PORTING.md)
- A port changes only its own folder. A change to the shared system is a
  separate pull request ([CONTRIBUTING.md](../CONTRIBUTING.md)).
