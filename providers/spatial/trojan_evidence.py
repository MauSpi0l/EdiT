"""Bounded exact-evidence scheduling shared by spatial review stages.

Deterministic work quotas, not wall-clock deadlines. Cache is per source/session.
Only cache pure computations: no provider calls, mutable journal or temporal state.
"""
import hashlib,json,copy
from collections import OrderedDict

def evidence_key(stage,version,inputs):
    return hashlib.sha256(json.dumps([stage,version,inputs],sort_keys=True,separators=(',',':'),allow_nan=False).encode()).hexdigest()

class EvidenceScheduler:
    def __init__(self,budget,capacity=64):
        if type(budget)!=int or not 0<=budget<=120 or type(capacity)!=int or not 1<=capacity<=128:
            raise ValueError('scheduler budget')
        self.budget=budget;self.capacity=capacity;self.cache=OrderedDict()
        self.audit=dict(executed=0,reused=0,deferred=0,evicted=0)
    def stage(self,name,version,inputs,compute):
        key=evidence_key(name,version,inputs)
        if key in self.cache:
            self.cache.move_to_end(key);self.audit['reused']+=1
            return 'exact_reuse',copy.deepcopy(self.cache[key])
        if self.audit['executed']>=self.budget:
            self.audit['deferred']+=1;return 'deferred_budget',None
        result=compute()
        self.audit['executed']+=1;self.cache[key]=copy.deepcopy(result)
        if len(self.cache)>self.capacity:
            self.cache.popitem(last=False);self.audit['evicted']+=1
        return 'computed',result
