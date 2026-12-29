# the box says when this computer's image has a newer version
# (/run/commonty-image.json, docs/design/images.md, Computers)
if [ -r /run/commonty-image.json ] && grep -q '"newer":true' /run/commonty-image.json; then
  echo "A newer version of this computer's image is ready: Reset system, keep my files, in the app's Computers page."
fi
