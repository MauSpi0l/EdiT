#!/usr/bin/env python3
"""Optional authoring tool. Converts user-provided font outlines to editable vector layers.
Simple Latin text only: no complex shaping, kerning or ligatures. No font embedded.
"""
import argparse, json, math, pathlib, unicodedata
from fontTools.ttLib import TTFont
from fontTools.pens.basePen import BasePen
class Pen(BasePen):
    def __init__(self,glyphset):super().__init__(glyphset);self.paths=[];self.cur=[]
    def _moveTo(self,p):self.cur=[p]
    def _lineTo(self,p):self.cur.append(p)
    def _qCurveToOne(self,c,p):
        a=self.cur[-1]
        for j in range(1,13):
            t=j/12;self.cur.append(tuple((1-t)**2*a[i]+2*(1-t)*t*c[i]+t*t*p[i] for i in range(2)))
    def _curveToOne(self,b,c,p):
        a=self.cur[-1]
        for j in range(1,17):
            t=j/16;self.cur.append(tuple((1-t)**3*a[i]+3*(1-t)**2*t*b[i]+3*(1-t)*t*t*c[i]+t**3*p[i] for i in range(2)))
    def _closePath(self):
        if len(self.cur)>2:self.paths.append(self.cur)
        self.cur=[]
    def _endPath(self):self._closePath()
def key(frame,value):return dict(frame=frame,value=value,bezier=[.2,0,.2,1])
def build(font,text,template,frames):
    text=unicodedata.normalize('NFC',text)
    if not 1<=len(text)<=64 or any(not(c==' ' or ('LATIN' in unicodedata.name(c,'') and c.isalpha()) or c in '0123456789!?.,:-') for c in text):raise ValueError('simple Latin letters, digits and selected punctuation only')
    f=TTFont(font); glyphset=f.getGlyphSet(); cmap=f.getBestCmap(); units=f['head'].unitsPerEm; advance=0; glyphs=[]
    for c in text:
        if ord(c) not in cmap:raise ValueError(f'missing glyph {c!r}')
        name=cmap[ord(c)];g=glyphset[name];pen=Pen(glyphset);g.draw(pen);glyphs.append((advance,pen.paths));advance+=g.width
    scale=min(.15/units,1.30/max(advance,1)); layers=[]
    for j,(offset,contours) in enumerate(glyphs):
        if not contours:continue
        flat=[p for q in contours for p in q];minx=min(p[0] for p in flat);maxx=max(p[0] for p in flat);miny=min(p[1] for p in flat);maxy=max(p[1] for p in flat);w=maxx-minx;h=maxy-miny
        if w<=0 or h<=0 or len(flat)>4096 or len(contours)>64:raise ValueError('glyph complexity exceeds path limits')
        x=(offset+(minx+maxx)/2-advance/2)*scale;y=-(miny+maxy)/2*scale+.05;start=j*2;end=frames
        if start+16>=end:raise ValueError('duration too short for staggered entrance')
        points=[[[max(-.5,min(.5,(px-minx)/w-.5)),max(-.5,min(.5,.5-(py-miny)/h))] for px,py in c] for c in contours]
        y0=y+(.12 if template=='rise' else 0); x0=x+(-.15 if template=='slide' else 0)
        layers.append(dict(id=f'glyph-{j}',start=start,end=end,shape=dict(kind='path',contours=points),paint=dict(kind='solid',rgb=[.82,.86,.95]),x=[key(0,x0),key(14,x)],y=[key(0,y0),key(14,y)],width=max(.001,w*scale),height=max(.001,h*scale),rotation=[key(0,-15 if template=='rotate' else 0),key(14,0)],opacity=[key(0,0),key(10,1),key(end-start-2,1),key(end-start-1,0)]))
    return {'motion':{'layers':layers,'shutter':.5,'temporal_samples':4}}
def main():
    p=argparse.ArgumentParser();p.add_argument('--font',required=True);p.add_argument('--text',required=True);p.add_argument('--template',choices=['rise','slide','rotate'],default='rise');p.add_argument('--frames',type=int,default=180);p.add_argument('--out',required=True);a=p.parse_args();style=build(a.font,a.text,a.template,a.frames)
    with open(a.out,'x',encoding='utf-8') as f:json.dump(style,f,indent=2)
if __name__=='__main__':main()
