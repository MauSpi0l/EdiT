#!/usr/bin/env python3
"""Explicit one-job dialogue chain. Local optional providers; final mastering via compiled native CLI.
Rejects uncertain alignment or failed loudness. Source files and selected music are untouched.
"""
import argparse, json, pathlib, subprocess, sys, tempfile, shutil, os
import audio_providers as ap
P=pathlib.Path

def main():
    p=argparse.ArgumentParser();p.add_argument('input',type=P);p.add_argument('out',type=P);p.add_argument('--editor',required=True,type=P);p.add_argument('--restoration',choices=['dsp','rnnoise','deepfilter','legacy'],default='legacy');p.add_argument('--provider-exe',type=P);p.add_argument('--model',type=P);p.add_argument('--model-sha256');p.add_argument('--noise',type=P);p.add_argument('--dereverb',action='store_true');p.add_argument('--profile',choices=['natural','balanced','wind','broadcast'],default='balanced');p.add_argument('--lufs',type=float,default=-16);a=p.parse_args()
    if a.out.exists():raise FileExistsError(a.out)
    exe=a.editor.resolve(strict=True);source=a.input.resolve(strict=True);h=ap.digest(source);a.out.parent.mkdir(parents=True,exist_ok=True)
    with tempfile.TemporaryDirectory(dir=a.out.parent,prefix='.dialogue-') as t:
        t=P(t);final=t/'publish';final.mkdir();current=t/'dialogue-input.wav';ap.wav(current,ap.raw(source));stages=[]
        def provider(mode,params):
            nonlocal current
            bundle=t/f'stage-{len(stages)}';subprocess.run([sys.executable,str(P(__file__).with_name('audio_providers.py')),mode,str(current),str(bundle),*map(str,params)],check=True);current=bundle/'dialogue.wav';stages.append(json.loads((bundle/'report.json').read_text()));
        if a.dereverb:provider('wpe',[])
        if a.restoration!='legacy':
            params=[]
            if a.restoration=='dsp':
                if not a.noise:raise ValueError('DSP calibration requires noise-only file')
                params+=['--exe',exe,'--noise',a.noise]
            if a.provider_exe:params+=['--exe',a.provider_exe]
            if a.model:params+=['--model',a.model,'--model-sha256',a.model_sha256 or '']
            provider(a.restoration,params)
        cmd=[str(exe),'voice-master','--input',str(current),'--profile',a.profile,'--lufs',str(a.lufs),'--out',str(final/'dialogue.wav')]
        if a.restoration!='legacy':cmd+=['--noise-db','0'] # avoid repeat spectral denoise; mastering still applies profile EQ/dynamics.
        result=subprocess.check_output(cmd,text=True);stages.append(json.loads(result));x=ap.raw(source);y=ap.raw(final/'dialogue.wav');_,lags=ap.check_aligned(x,y)
        if len(x)!=len(y):raise ValueError('final master length changed')
        if ap.digest(source)!=h:raise ValueError('source changed')
        (final/'report.json').write_text(json.dumps({'source_sha256':h,'stages':stages,'lag_samples':lags,'output_frames':len(y),'scope':'mono voice processing, explicit provider selection'},indent=2),encoding='utf-8');final.rename(a.out)
if __name__=='__main__':main()
