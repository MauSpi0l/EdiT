import unittest,copy
from closure_audit import audit,compare,rates,DEV,EVAL
def fixture():
    a=rates((12,1,0));b=rates((12,2,0));c=rates((11,1,1))
    r=dict(chosen='low_geometry',promotion_variant='low_geometry',models=dict(low_geometry=dict(profile='geometry',route='low',features=['x'],calibration=a)),results={},rows=[])
    for s in DEV+EVAL:
        r['results'][s]=dict(low_geometry=a,r19_lazy=b,r19_masked=c,adaptive=a,box_tp=12,high_box_tp=12,low_raw_oracle=12,high_raw_oracle=12,iou75=dict(low_geometry=a))
        for i in range(12):
            r['rows'].append(dict(split=s,image=s+str(i),pixel_sha256='a'*64,annotation_sha256='b'*64,objects=1,matched=1,metrics=rates((1,int(i==0),0)),box_tp=1,high_box_tp=1,low_raw_oracle=1,high_raw_oracle=1))
    r['qualification']=dict(eligible=True,profile='low_geometry',variant='low_geometry',route='low',reasons=[])
    return copy.deepcopy(r)
class Tests(unittest.TestCase):
    def test_pass(self):
        r=fixture();a=audit(r);self.assertEqual(a['evaluation_objects'],48);self.assertTrue(a['gate']['eligible']);self.assertTrue(compare(r,r)['pass_regression'])
    def test_bad_metric(self):
        r=fixture();r['results']['final_holdout']['low_geometry']=dict(rates((12,1,0)),precision=.1)
        with self.assertRaises(ValueError):audit(r)
    def test_bad_identity(self):
        r=fixture();s=copy.deepcopy(r);s['rows'][0]['pixel_sha256']='c'*64
        with self.assertRaises(ValueError):compare(r,s)
    def test_gate_failure(self):
        r=fixture();r['results']['final_holdout']['low_geometry']=rates((11,1,1));r['rows'][-1]['metrics']=rates((0,0,1));r['rows'][-1]['matched']=0
        r['qualification']=dict(eligible=False,profile='low_geometry',variant='low_geometry',route='low',reasons=['final_holdout:lost_true_positive'])
        # A lower aggregate precision than the balanced profile is also possible.
        a=audit(r);self.assertFalse(a['gate']['eligible'])
if __name__=='__main__':unittest.main()
