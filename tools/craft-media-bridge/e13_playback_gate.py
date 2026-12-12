"""E13 physical qualification, reusing R11 raw ETW/WASAPI/color oracles.
No acquisition, no synthetic certification. All input files must be independently
collected on real hardware and reviewed for provenance."""
import argparse,json,pathlib,re,wave
from fractions import Fraction
import physical_evidence_r11 as r

MODES={(1920,1080,60,1),(3840,2160,30,1),(3840,2160,60,1)}
def validate_session(meta, native, session, expected_head):
    r.require(re.fullmatch('[0-9a-f]{40}',expected_head) is not None and meta['head_sha']==expected_head,'exact candidate mismatch')
    mode=tuple(meta[k] for k in ('width','height','fps_num','fps_den'))
    r.require(mode in MODES,'unsupported E13 certification case')
    w,h,num,den=mode;expected=meta['expected_frames']
    r.require(all((int(n['width']),int(n['height']),int(n['swapchain_format']))==(w,h,24) for n in native),'actual swapchain geometry or R10G10B10A2 format mismatch')
    r.require(session['scope']=='dxgi_present_ack_not_physical' and session['revision']==meta['revision'] and session['document_sha256']==meta['document_sha256'],'Studio revision mismatch')
    r.require(session['requested_route']=='d3d11_mf_unified','unified route required')
    b=session['backend'];f=b['e13_full_generation'];v=f['video']
    r.require((f['width'],f['height'],f['rate']['num'],f['rate']['den'])==mode,'backend timeline geometry mismatch')
    r.require(session['requested_frames']==expected and b['prepared_frames']==expected and v['samples']==expected,'incomplete session coverage')
    r.require(session['presented_frames']==b['present_acknowledgements'] and len(native)==b['present_acknowledgements'],'native and Studio ACK coverage mismatch')
    r.require(f['present_ack']['samples']==b['present_acknowledgements'] and b['device_recovery_skips']==0,'missing ACK samples or device recovery')
    r.require(b['last_video']['active_route']=='d3d11_mf_unified','final active route not unified')
    period=Fraction(1_000_000*den,num)
    r.require(type(v['p99_upper_us']) is int and 0<=v['over_budget']<=expected,'invalid backend timing')
    return dict(mode=list(mode),frame_budget_us=float(period),video_p99_upper_us=v['p99_upper_us'],video_over_budget=v['over_budget'],
        checks={'video_preparation_p99':v['p99_upper_us']<=period,'logical_rebuffer':session['rebuffer_events']==0,'logical_drop_fraction':session['dropped_frames']/expected<=.001,'no_expired_present':b['expired_present_tickets']==0})

def capture(args):
    meta=json.loads(args.meta.read_text());session=json.loads(args.studio_metrics.read_text())
    paths={'native':args.native,'presentmon':args.presentmon,'reference':args.reference,'color':args.color,'studio_metrics':args.studio_metrics,**{'audio_'+k:args.audio/k for k in ('format.json','complete.json','packets.csv','audio.raw')}}
    for k,p in paths.items():r.require(p.is_file() and p.stat().st_size>0 and r.sha(p)==meta['sha256'][k],'missing or mismatched evidence '+k)
    native=r.read_csv(args.native);backend=validate_session(meta,native,session,args.expected_head)
    displayed,video=r.join_present(native,r.read_csv(args.presentmon))
    with wave.open(str(args.reference),'rb') as w:
        r.require(abs(w.getnframes()/w.getframerate()-meta['expected_frames']*meta['fps_den']/meta['fps_num'])<=1/48000,'reference duration mismatch')
    audio=r.align_audio(args.audio,args.reference,displayed)
    physical=r.evaluate(meta,displayed,video,audio,r.color_gate(r.read_csv(args.color)))
    passed=physical['status']=='PASS_EVIDENCE_THRESHOLDS' and all(backend['checks'].values())
    return dict(status='PASS_EVIDENCE_THRESHOLDS' if passed else 'FAIL_EVIDENCE_THRESHOLDS',head_sha=args.expected_head,backend=backend,physical=physical,sha256=meta['sha256'],scope='one E13 physical case; provenance must be independently reviewed; preparation budget is not photon latency')

if __name__=='__main__':
    p=argparse.ArgumentParser();p.add_argument('--expected-head',required=True)
    for k in ('meta','native','presentmon','audio','reference','color','studio-metrics','output'):p.add_argument('--'+k,type=pathlib.Path,required=True)
    a=p.parse_args();r.require(not a.output.exists(),'new evidence destination required');result=capture(a)
    with a.output.open('x') as f:json.dump(result,f,indent=2)
    print(json.dumps(result));raise SystemExit(0 if result['status']=='PASS_EVIDENCE_THRESHOLDS' else 1)
