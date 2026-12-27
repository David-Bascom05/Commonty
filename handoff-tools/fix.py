import sys
p=sys.argv[1]+'/app/tauri/src/doortest.rs'; t=open(p).read()
a='''let titles: Vec<Value> = plan["plan"].as_array().cloned().unwrap_or_default();'''
assert t.count(a)==1
open(p,'w').write(t.replace(a,'''let titles: Vec<Value> = (0..plan["plan"].as_array().map_or(0, Vec::len)).map(|i| json!({ "at": i })).collect();'''))
