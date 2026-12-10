"""R7 preflight without model weights: prompt ordering, decoder shapes and retries.
This validates the adapter, not real SAM2 numerical parity or acceleration."""
import contextlib,sys,types,unittest
from unittest.mock import patch
import numpy as np
from semantic_masks_r19 import gather,raw_choice
class FakePredictor:
    def __init__(self,model):self.image=None
    def set_image(self,rgb):self.image=rgb
    def predict(self,box,multimask_output):
        b=np.asarray(box);single=b.ndim==1;boxes=b.reshape(-1,4)
        count=3 if multimask_output else 1
        masks=[];scores=[];logits=[]
        for x,y,xx,yy in boxes.astype(int):
            m=np.zeros(self.image.shape[:2],np.float32);m[y:yy,x:xx]=1
            masks.append(np.repeat(m[None],count,axis=0))
            p=.2 if multimask_output and x in (5,9) else .95
            scores.append(np.full(count,p,np.float32))
            logits.append(np.full((count,4,4),2.,np.float32))
        out=tuple(np.asarray(v) for v in (masks,scores,logits))
        return tuple(v[0] for v in out) if single else out
class Adapter(unittest.TestCase):
    def test_batch_order_retry_and_exact_mask(self):
        modules={
            'learned_provider':types.SimpleNamespace(torch_cpu=lambda:types.SimpleNamespace(inference_mode=contextlib.nullcontext)),
            'sam2':types.ModuleType('sam2'),
            'sam2.sam2_image_predictor':types.SimpleNamespace(SAM2ImagePredictor=FakePredictor)}
        rgb=np.zeros((32,32,3),np.uint8)
        selection={'regions':[{'bbox':[x/32,2/32,8/32,8/32]} for x in (1,5,9,13,17)]}
        with patch.dict(sys.modules,modules):
            serial,a=gather(rgb,selection,None,decoder_batch=1)
            batch,b=gather(rgb,selection,None,decoder_batch=4)
        self.assertEqual(a['decoder_calls'],7)
        self.assertEqual(b['decoder_calls'],3)
        self.assertEqual(a['retry_calls'],b['retry_calls'])
        self.assertEqual(a['image_embeddings'],b['image_embeddings'])
        for s,t in zip(serial,batch):
            self.assertEqual(s['prompt'],t['prompt'])
            x,y=raw_choice(s),raw_choice(t)
            self.assertIsNotNone(x);self.assertIsNotNone(y)
            self.assertEqual(x['accept_reason'],y['accept_reason'])
            np.testing.assert_array_equal(x['mask'],y['mask'])
    def test_injected_failure_aborts_and_fresh_retry_preserves_order(self):
        class Flaky(FakePredictor):
            failed=False
            def predict(self,box,multimask_output):
                if np.asarray(box).ndim==2 and not multimask_output and not Flaky.failed:
                    Flaky.failed=True
                    raise RuntimeError('injected decoder retry failure')
                return super().predict(box,multimask_output)
        modules={
            'learned_provider':types.SimpleNamespace(torch_cpu=lambda:types.SimpleNamespace(inference_mode=contextlib.nullcontext)),
            'sam2':types.ModuleType('sam2'),
            'sam2.sam2_image_predictor':types.SimpleNamespace(SAM2ImagePredictor=Flaky)}
        rgb=np.zeros((32,32,3),np.uint8)
        selection={'regions':[{'bbox':[x/32,2/32,8/32,8/32]} for x in (1,5,9,13,17)]}
        with patch.dict(sys.modules,modules):
            with self.assertRaisesRegex(RuntimeError,'injected decoder retry failure'):
                gather(rgb,selection,None,decoder_batch=4)
            rows,stats=gather(rgb,selection,None,decoder_batch=4)
            serial,_=gather(rgb,selection,None,decoder_batch=1)
        self.assertEqual([r['prompt'] for r in rows],list(range(5)))
        self.assertEqual(stats['retry_calls'],2)
        for a,b in zip(rows,serial):
            np.testing.assert_array_equal(raw_choice(a)['mask'],raw_choice(b)['mask'])
if __name__=='__main__':unittest.main()
