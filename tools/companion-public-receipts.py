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
root="https://api.github.com/repos/native-rs/path/"
release=get_json(root+"releases/tags/"+m["tag"])
latest=get_json(root+"releases/latest")
check(m["tag"]=="light-v0.3.8" and m["version"]=="0.1.3","unexpected companion version")
check(release["tag_name"]==m["tag"] and not release["draft"] and not release["prerelease"],"not normal publicly visible release")
check(get_json(root+"commits/"+m["tag"])["sha"]==m["path_commit"],"release source moved")
check(latest["tag_name"]==m["expected_full_latest"] and get_json(root+"commits/"+latest["tag_name"])["sha"]==m["expected_full_commit"],"full Path Latest changed")
a={x["name"]:x for x in release["assets"]}
check(len(release["assets"])==len(a)==6 and set(a)==set(m["assets"]),"unexpected release files")
for name, spec in sorted(m["assets"].items()):
    url="https://github.com/native-rs/path/releases/download/"+m["tag"]+"/"+name
    check(a[name]["browser_download_url"]==url and a[name]["size"]==spec["bytes"] and a[name]["digest"]=="sha256:"+spec["sha256"],"wrong asset record")
    with request(url) as r: body=r.read(spec["bytes"]+1)
    check(len(body)==spec["bytes"] and hashlib.sha256(body).hexdigest()==spec["sha256"],"wrong public bytes: "+name)
    if name.endswith(".sha256"):
        exe=name[:-7]; check(body.decode("ascii").splitlines()==[m["assets"][exe]["sha256"]+"  "+exe],"wrong sidecar")
    print("PUBLIC",name,spec["bytes"],spec["sha256"])
print("Latest remains",latest["tag_name"])
