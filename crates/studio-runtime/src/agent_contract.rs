//! Compact, versioned agent discovery contract. No transport or arbitrary execution.
use super::*;
#[derive(Clone,Copy,Serialize)]pub struct Operation{pub id:u16,pub name:&'static str,pub owner:&'static str,pub formula:&'static str,pub mutates:bool}
pub const OPS:&[Operation]=&[
Operation{id:1,name:"media.identity",owner:"studio",formula:"SHA256(bytes)",mutates:false},
Operation{id:2,name:"rhythm.analyze",owner:"audio-analysis",formula:"flux=sum(max(0,log(1+mag_t)-log(1+mag_prev)))",mutates:false},
Operation{id:3,name:"editorial.score",owner:"audio-analysis",formula:"score=wr*r+wa*a+ws*s",mutates:false},
Operation{id:4,name:"motion.interpolate",owner:"motion-graphics",formula:"v=a+(b-a)*bezier(t)",mutates:false},
Operation{id:5,name:"project.edit",owner:"studio",formula:"validate(next) AND locked_positions_unchanged",mutates:true},
Operation{id:6,name:"automation.order",owner:"studio",formula:"topological_order(DAG)",mutates:false},
];
pub fn catalog()->Result<Value>{Ok(json!({"version":1,"digest":key(&OPS)?,"operations":OPS,"transport":"not_implemented"}))}
pub fn describe(id:u16)->Result<Value>{let op=OPS.iter().find(|x|x.id==id).ok_or_else(||err("Unknown operation"))?;Ok(serde_json::to_value(op)?)}
#[cfg(test)]mod tests{use super::*;#[test]fn stable(){assert_eq!(catalog().unwrap(),catalog().unwrap());assert_eq!(describe(3).unwrap()["owner"],"audio-analysis");}#[test]fn unique(){let mut ids=HashSet::new();let mut names=HashSet::new();assert!(OPS.iter().all(|o|ids.insert(o.id)&&names.insert(o.name)));assert!(describe(999).is_err());}}
