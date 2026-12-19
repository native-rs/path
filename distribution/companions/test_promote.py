import copy,json,tempfile,unittest
from pathlib import Path
import promote as p

BASE = 'a'*40
TARGET = 'b'*40
HEAD = 'c'*40

class Mock:
    def __init__(self,m):
        self.m=m;self.ref=None;self.release=None;self.writes=[]
        self.latest={'id':73,'tag_name':'v0.3.73','draft':False,'prerelease':False}
        self.bad_digest=False;self.fail_upload=False;self.drift=0;self.queries=0
    def get(self,k,maybe=False):
        if k=='releases/latest':
            self.queries+=1
            if self.drift and self.queries==self.drift:self.latest['tag_name']='v0.3.74'
            return dict(self.latest)
        if k=='commits/v0.3.73':return {'sha':BASE}
        if k=='commits/'+TARGET:return {'sha':TARGET}
        if k=='commits/'+self.m['tag']:return {'sha':self.ref}
        if k=='git/ref/tags/'+self.m['tag']:return {'object':{'sha':self.ref}} if self.ref else None
        if k in ('releases/99','releases/tags/'+self.m['tag']):return copy.deepcopy(self.release)
        raise AssertionError(k)
    def prior(self,_):return copy.deepcopy(self.release)
    def json(self,k,method,body):
        self.writes.append((method,k,dict(body)))
        assert body['make_latest']=='false'
        if k=='releases' and method=='POST':
            assert self.release is None
            self.release=dict(body,id=99,assets=[])
        elif k=='releases/99' and method=='PATCH':
            assert self.release['draft'] and len(self.release['assets'])==6
            self.release.update(body);self.ref=TARGET
        else: raise AssertionError((k,method))
        return copy.deepcopy(self.release)
    def upload(self,rid,n,b):
        if self.fail_upload and len(self.release['assets'])==2:raise TimeoutError('simulated outage')
        rec={'name':n,'state':'uploaded','size':len(b),'digest':'sha256:'+p.hashbytes(b)}
        if self.bad_digest:rec['digest']='sha256:'+'0'*64
        self.writes.append(('upload',n));self.release['assets'].append(rec)
        return rec

class Promotion(unittest.TestCase):
    def setUp(self):
        self.tmp=tempfile.TemporaryDirectory();self.addCleanup(self.tmp.cleanup)
        self.root=Path(self.tmp.name);self.dir=self.root/'exact';self.dir.mkdir()
        self.m={'tag':'light-v0.3.6','version':'0.1.1','path_commit':TARGET,'expected_full_commit':BASE,
                'expected_full_latest':'v0.3.73','assets':{}}
        for app in ('Peek','Find','Disk'):
            n=app+'-Preview-Setup-0.1.1-x64.exe';b=('MZ'+app).encode()
            for f,v in ((n,b),(n+'.sha256',(p.hashbytes(b)+'  '+n+'\r\n').encode())):
                (self.dir/f).write_bytes(v);self.m['assets'][f]={'bytes':len(v),'sha256':p.hashbytes(v)}
        self.files=p.validated_files(self.m,self.dir);self.git=Mock(self.m)
        self.notes='- Русское описание изменений'
    def publish(self):return p.publish(self.git,self.m,self.notes,self.files)
    def test_regular_non_latest_commits_only_after_all_six(self):
        self.publish()
        self.assertEqual(self.git.queries,3);self.assertEqual(len(self.git.writes),8)
        self.assertEqual(self.git.writes[0][0],'POST');self.assertEqual(self.git.writes[-1][0],'PATCH')
        self.assertFalse(self.git.release['prerelease']);self.assertFalse(self.git.release['draft']);self.assertEqual(self.git.latest['id'],73)
    def test_exact_published_noop(self):
        self.publish();self.git.writes.clear();self.assertEqual(self.publish(),p.NO_CHANGE);self.assertFalse(self.git.writes)
    def test_existing_unowned_tag_is_untouched(self):
        self.git.ref='d'*40
        with self.assertRaises(ValueError):self.publish()
        self.assertFalse(self.git.writes)
    def test_partial_upload_preserves_draft_and_no_retry_writes(self):
        self.git.fail_upload=True
        with self.assertRaises(TimeoutError):self.publish()
        self.assertTrue(self.git.release['draft']);self.assertEqual(len(self.git.release['assets']),2)
        self.git.writes.clear()
        with self.assertRaises(ValueError):self.publish()
        self.assertFalse(self.git.writes)
    def test_wrong_server_digest_never_publishes(self):
        self.git.bad_digest=True
        with self.assertRaises(ValueError):self.publish()
        self.assertTrue(self.git.release['draft'])
    def test_drift_while_uploading_preserves_draft_and_new_full(self):
        self.git.drift=2
        with self.assertRaises(ValueError):self.publish()
        self.assertTrue(self.git.release['draft']);self.assertEqual(self.git.latest['tag_name'],'v0.3.74')
    def test_bad_existing_asset_no_write(self):
        self.publish();self.git.release['assets'].pop();self.git.writes.clear()
        with self.assertRaises(ValueError):self.publish()
        self.assertFalse(self.git.writes)
    def test_wrong_existing_target_no_write(self):
        self.publish();self.git.ref=HEAD;self.git.writes.clear()
        with self.assertRaises(ValueError):self.publish()
        self.assertFalse(self.git.writes)
    def test_unknown_asset_refused(self):
        (self.dir/'Path-Rebuilt-Preview-Setup-0.3.73.exe').write_bytes(b'MZ')
        with self.assertRaises(ValueError):p.validated_files(self.m,self.dir)
    def test_swapped_files_refused(self):
        n=next(iter(self.m['assets']));(self.dir/n).write_bytes(b'changed')
        with self.assertRaises(ValueError):p.validated_files(self.m,self.dir)
    def marker(self):
        tag=self.m['tag'];mf=self.root/(tag+'.json'); nf=self.root/(tag+'.notes.md')
        mf.write_text(json.dumps(self.m));nf.write_text(self.notes)
        (self.root/'promotions').mkdir();mk=self.root/'promotions'/(tag+'.md')
        mk.write_text(json.dumps({'schema':1,'tag':tag,'reviewed_main':BASE,'manifest_sha256':p.hashbytes(mf.read_bytes()),
                                  'notes_sha256':p.hashbytes(nf.read_bytes())}))
        return lambda *args:'A\0distribution/companions/promotions/'+tag+'.md\0'
    def test_marker_only_bound_to_reviewed_main(self):
        m,n=p.binding(BASE,HEAD,self.marker(),self.root)
        self.assertEqual((m,n),(self.m,self.notes))
    def test_mixed_push_not_a_marker(self):
        git=self.marker()
        with self.assertRaises(ValueError):p.binding(BASE,HEAD,lambda *a:git()+ 'M\0other\0',self.root)
    def test_modified_marker_is_not_a_release_trigger(self):
        git=self.marker()
        with self.assertRaises(ValueError):p.binding(BASE,HEAD,lambda *a:'M'+git()[1:],self.root)
    def test_manifest_and_notes_locked(self):
        git=self.marker()
        (self.root/(self.m['tag']+'.notes.md')).write_text('changed')
        with self.assertRaises(ValueError):p.binding(BASE,HEAD,git,self.root)
    def test_other_parent_no_write(self):
        with self.assertRaises(ValueError):p.binding(TARGET,HEAD,self.marker(),self.root)

if __name__=='__main__':unittest.main()
