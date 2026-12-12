import base64
import binascii
import os
import subprocess
import sys
import xml.etree.ElementTree as ET
from pathlib import Path


def main():
    dmg, notes = map(Path, sys.argv[1:])
    key = os.environ.pop("SPARKLE_PRIVATE_KEY", "").strip()
    if not key:
        sys.exit("::error::SPARKLE_PRIVATE_KEY is required for a stable release.")

    signing = subprocess.run(
        ["sign_update", "--ed-key-file", "-", "-p", str(dmg)],
        input=key + "\n",
        text=True,
        capture_output=True,
    )
    if signing.returncode:
        sys.exit("::error::Sparkle could not sign the DMG with SPARKLE_PRIVATE_KEY.")
    signature = signing.stdout.strip()
    try:
        signature_size = len(base64.b64decode(signature, validate=True))
    except binascii.Error:
        signature_size = 0
    if signature_size != 64:
        sys.exit("::error::Sparkle returned an invalid EdDSA signature.")

    version = os.environ["VERSION"]
    tag = os.environ["TAG"]
    repo = os.environ["GH_REPO"]
    namespace = "{http://www.andymatuschak.org/xml-namespaces/sparkle}"
    ET.register_namespace("sparkle", namespace[1:-1])
    rss = ET.Element("rss", version="2.0")
    channel = ET.SubElement(rss, "channel")
    ET.SubElement(channel, "title").text = "Kanban Updates"
    item = ET.SubElement(channel, "item")
    ET.SubElement(item, "title").text = f"Kanban {version}"
    ET.SubElement(item, namespace + "version").text = os.environ["BUILD_NUMBER"]
    ET.SubElement(item, namespace + "shortVersionString").text = version
    ET.SubElement(item, namespace + "minimumSystemVersion").text = "26.0"
    ET.SubElement(item, "description", {namespace + "format": "markdown"}).text = notes.read_text(encoding="utf-8")
    ET.SubElement(
        item,
        "enclosure",
        {
            "url": f"https://github.com/{repo}/releases/download/{tag}/{dmg.name}",
            "length": str(dmg.stat().st_size),
            namespace + "edSignature": signature,
            "type": "application/octet-stream",
        },
    )
    ET.indent(rss)
    ET.ElementTree(rss).write(dmg.with_name("appcast.xml"), encoding="utf-8", xml_declaration=True)


if __name__ == "__main__":
    main()
