//! Independent radix-2 Cooley–Tukey FFT. Forward transform is unnormalized.
pub struct Fft { n:usize, reversed:Vec<usize>, twiddles:Vec<(f32,f32)> }
impl Fft {
 pub fn new(n:usize)->Self {
  assert!(n>=2 && n.is_power_of_two());
  let bits=n.trailing_zeros();
  let reversed=(0..n).map(|i|i.reverse_bits()>>(usize::BITS-bits)).collect();
  let twiddles=(0..n/2).map(|k|{let a= -std::f64::consts::TAU*k as f64/n as f64;(a.cos() as f32,a.sin() as f32)}).collect();
  Self{n,reversed,twiddles}
 }
 pub fn forward(&self, x:&mut [(f32,f32)]) {
  assert_eq!(x.len(),self.n);
  for i in 0..self.n {let j=self.reversed[i];if j>i{x.swap(i,j)}}
  let mut width=2;
  while width<=self.n {let half=width/2;let step=self.n/width;
   for block in x.chunks_exact_mut(width){for j in 0..half{let (a,b)=block[j];let (c,d)=block[j+half];let (wr,wi)=self.twiddles[j*step];let tr=c*wr-d*wi;let ti=c*wi+d*wr;block[j]=(a+tr,b+ti);block[j+half]=(a-tr,b-ti);}}
   if width==self.n{break} width*=2;
  }
 }
}
#[cfg(test)]mod tests{use super::*;
 #[test]fn impulse(){let mut x=vec![(0.,0.);16];x[0]=(1.,0.);Fft::new(16).forward(&mut x);assert!(x.iter().all(|&(r,i)|(r-1.).abs()<1e-6&&i.abs()<1e-6));}
 #[test]fn agrees_with_dft(){let n=64;let original:Vec<_>=(0..n).map(|i|((i as f32*0.31).sin(),(i as f32*0.17).cos())).collect();let mut x=original.clone();Fft::new(n).forward(&mut x);for(k,&(r,i))in x.iter().enumerate(){let (mut er,mut ei)=(0.,0.);for(j,&(a,b))in original.iter().enumerate(){let t= -std::f64::consts::TAU*(j*k)as f64/n as f64;er+=a as f64*t.cos()-b as f64*t.sin();ei+=a as f64*t.sin()+b as f64*t.cos();}assert!((r as f64-er).abs()<0.0001&&(i as f64-ei).abs()<0.0001);}}
}
