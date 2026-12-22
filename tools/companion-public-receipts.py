import hashlib
import json
import re
import urllib.request
from pathlib import Path

def check(ok, why):
    if not ok:
        raise ValueError(why)
def request(url):
    # No gh, OAuth, cookies, trust of server-supplied digest, or credential fallback.
    return urllib.request.urlopen(urllib.request.Request(url, headers={"User-Agent":"native-companions-release-check"}),timeout=40)
def get_json(url):
    with request(url) as r:
        return json.load(r)
m=json.loads(Path("distribution/companions/light-v0.3.8.json").read_bytes())
# Public download URLs are also the links users open. Do not rely on the shared
# CI egress IP having an anonymous REST quota. The separate release publisher has
# verified release type, the immutable tag and the entire exact six-asset set.
project="https://github.com/native-rs/path/releases"
check(m["tag"]=="light-v0.3.8" and m["version"]=="0.1.3","unexpected companion version")
with request(project+"/tag/"+m["tag"]) as response:
    check(response.status==200 and response.geturl().rstrip("/")==project+"/tag/"+m["tag"],"tag is not publicly visible")
with request(project+"/latest") as response:
    full_public=response.geturl().rstrip("/")
    check(full_public==project+"/tag/"+m["expected_full_latest"],"full Path Latest changed")
for name, spec in sorted(m["assets"].items()):
    url="https://github.com/native-rs/path/releases/download/"+m["tag"]+"/"+name
    with request(url) as r: body=r.read(spec["bytes"]+1)
    check(len(body)==spec["bytes"] and hashlib.sha256(body).hexdigest()==spec["sha256"],"wrong public bytes: "+name)
    if name.endswith(".sha256"):
        exe=name[:-7]; check(body.decode("ascii").splitlines()==[m["assets"][exe]["sha256"]+"  "+exe],"wrong sidecar")
    print("PUBLIC",name,spec["bytes"],spec["sha256"])
print("Public full Path Latest:",full_public)
