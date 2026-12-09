//! Small observation-driven competing motion hypotheses, no heap allocation.
#[derive(Clone,Debug)]
pub struct Motion{enabled:bool,last:Option<[f64;2]>,a:[f64;2],error:[f64;2],count:u8}
impl Motion{
 pub fn new(enabled:bool)->Self{Self{enabled,last:None,a:[0.;2],error:[0.;2],count:0}}
 pub fn freeze(&mut self){self.last=None;self.a=[0.;2];self.count=0;self.error=[0.;2]}
 pub fn observe(&mut self,v:[f64;2],gap:u64,reliable:bool){
 if !self.enabled{return}
 if !reliable||gap!=1{self.freeze();return}
 if let Some(old)=self.last{
 let d=[v[0]-old[0],v[1]-old[1]];
 let norm=|a:[f64;2]|a[0].hypot(a[1]);
 let e0=norm(d);let e1=norm([d[0]-self.a[0],d[1]-self.a[1]]);
 for(i,e)in [e0,e1].into_iter().enumerate(){self.error[i]=if self.count==0{e}else{0.55*self.error[i]+0.45*e}}
 if norm(d)>0.08{self.freeze()}else{self.a=d;self.count=self.count.saturating_add(1)}
 }self.last=Some(v);
 }
 pub fn displacement(&self,base:[f64;2],dt:f64)->[f64;2]{
 if !self.enabled||self.count<2||dt>4.||self.error[1]>=0.75*self.error[0]||self.error[0]<1e-5{return [base[0]*dt,base[1]*dt]}
 let v=self.last.unwrap_or(base);let t=dt*(dt+1.)/2.;
 let cap=0.12*dt;[(v[0]*dt+self.a[0]*t).clamp(-cap,cap),(v[1]*dt+self.a[1]*t).clamp(-cap,cap)]
 }
}
#[cfg(test)]mod tests{use super::*;
#[test]fn acceleration_and_reset(){let mut m=Motion::new(true);for v in [0.01,0.02,0.03,0.04]{m.observe([v,0.],1,true)}assert!((m.displacement([0.04,0.],2.)[0]-0.11).abs()<1e-9);m.freeze();assert_eq!(m.displacement([0.04,0.],2.),[0.08,0.]);}
#[test]fn disabled_parity(){let mut m=Motion::new(false);for v in [0.01,0.02,0.03]{m.observe([v,0.],1,true)}assert_eq!(m.displacement([0.04,-0.01],3.),[0.12,-0.03]);}
}
