#[path = "../../../../core/pdf/edit/tests/support/mod.rs"]
mod support;
use commonty_pdf::Cancel; use commonty_shared_pdf::*; use serde_json::{json,Value};
use std::io::{Read,Write,BufRead,BufReader};
fn main(){ let s:&'static Sessions=Box::leak(Box::new(Sessions::new()));
 for c in std::net::TcpListener::bind("127.0.0.1:8123").unwrap().incoming(){ let mut c=c.unwrap(); std::thread::spawn(move||{
  let mut r=BufReader::new(c.try_clone().unwrap()); let mut l=String::new(); r.read_line(&mut l).unwrap(); let mut n=0; loop{let mut h=String::new(); if r.read_line(&mut h).unwrap()<3{break} if let Some(v)=h.to_lowercase().strip_prefix("content-length:"){n=v.trim().parse().unwrap()}}
  let mut b=vec![0;n]; r.read_exact(&mut b).unwrap(); let p=l.split(' ').nth(1).unwrap_or("/").split('?').next().unwrap().to_string();
  let (code,ty,body)=if let Some(k)=p.strip_prefix("/open/"){ (200,"text/plain",s.open(support::stream(&lease(k.parse().unwrap())),&Cancel::new()).unwrap().to_string().into_bytes()) }
  else if p=="/pdf"{ let a:Value=serde_json::from_slice(&b).unwrap(); let out=if a["do"]=="save"{ (||{let id=a["session"].as_u64().unwrap(); if std::path::Path::new("/tmp/pdf-try/h/fail").exists(){return Err("No space left on this device".to_string())} let v=s.get(id).ok_or("closed")?.changed(&a,&Cancel::new()).map_err(|e|e.to_string())?; let z=v.info().sizes(); Ok(json!({"session":s.replace(id,v),"pages":z,"beside":false}))})() } else if a["do"]=="sign" { (||{ if a["pin"].is_null(){return Ok(json!({"pin":true}))} if a["pin"]!="123456"{return Err("wrong PIN".to_string())} let id=a["session"].as_u64().unwrap(); let v=s.get(id).ok_or("closed")?.signed(a["name"].as_str().unwrap(),1_772_366_400,&[7;32],&Cancel::new()).map_err(|e|e.to_string())?; Ok(json!({"session":s.replace(id,v),"beside":false})) })() } else { s.handle(&a) };
    match out{Ok(v)=>(200,"application/json",v.to_string().into_bytes()),Err(e)=>(500,"text/plain",e.into_bytes())} }
  else if let Some(t)=p.strip_prefix("/tile/"){ let v:Vec<&str>=t.split('/').collect(); match s.tile(v[0].parse().unwrap(),v[1].parse().unwrap(),v[2].parse().unwrap(),&Cancel::new()){Ok(b)=>(200,"image/png",b),Err(e)=>(404,"text/plain",e.to_string().into_bytes())} }
  else { let f=if p.starts_with("/h/"){format!("/tmp/pdf-try{p}")}else{format!("app/web{p}")}; match std::fs::read(&f){Ok(b)=>(200,if f.ends_with("js"){"text/javascript"}else if f.ends_with("css"){"text/css"}else if f.ends_with("svg"){"image/svg+xml"}else{"text/html"},b),Err(_)=>(404,"text/plain",vec![])} };
  let _=write!(c,"HTTP/1.1 {code} X\r\ncontent-type: {ty}\r\ncontent-length: {}\r\ncache-control: no-store\r\nconnection: close\r\n\r\n",body.len()); let _=c.write_all(&body); }); } }

#[path = "form.rs"] mod f;
fn lease(n:usize)->Vec<(usize,String)>{ if n==9 {return f::form("/CO [12 0 R]")}  let mut o=support::objects(n); if n!=2 {return o} let l=o.len();
 let lines=["Lease of a house","The rent is EUR 900 a month, paid on the","first day of each month to the account of","the landlord. The first payment is due on","1 March 2026."];
 let mut t=String::from("BT /F1 12 Tf 30 340 Td 18 TL "); for x in lines { t+=&format!("({x}) Tj T* "); } t+="ET";
 for (i,(_,b)) in o.iter_mut().enumerate(){ if b.contains("(Page 1)"){ *b=format!("<< /Length {} >>\nstream\n{t}\nendstream",t.len()); } if i==l-1 { *b="<< /Length 21 >>\nstream\n1 0 0 RG 40 40 m 90 90 l S\nendstream".replace("21","27"); } } o }
