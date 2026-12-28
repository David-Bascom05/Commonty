use super::*;
/// Device-sealed upload checkpoint. Contains chunk metadata and keys, never
/// whole-file plaintext. The caller retains its encrypted source until commit.
#[derive(Serialize,Deserialize)]
pub struct StreamingEdit {
    edit:FileEdit,
    salt:Key,
    total:u64,
    size:u64,
    ids:Vec<String>,
    chunks:BTreeMap<String,Chunk>,
    metadata_bytes:usize,
}
impl Drop for StreamingEdit {fn drop(&mut self){use zeroize::Zeroize;for chunk in self.chunks.values_mut(){if let Some(key)=&mut chunk.key{key.zeroize();}}}}
impl StreamingEdit {
    pub fn offset(&self)->u64{self.size}
    pub fn complete(&self)->bool{self.size==self.total}
    pub fn namespace(&self)->&Namespace{&self.edit.namespace}
}
impl Content<'_> {
    pub fn begin_streaming_edit(&mut self,mut edit:FileEdit,total:u64)->Result<StreamingEdit,String>{
        if edit.namespace!=self.namespace || !valid_name(&edit.name) || !edit.bytes.is_empty(){return Err("invalid streaming shared intent".into());}
        if self.head.sequence==0{self.commit()?;}
        edit.bytes.clear();Ok(StreamingEdit{edit,salt:self.manifest.logical.salt,total,size:0,ids:vec![],chunks:BTreeMap::new(),metadata_bytes:1024})
    }
    /// One fixed plaintext chunk per call. No file entry becomes visible until
    /// finish_streaming_edit followed by the normal durable commit succeeds.
    pub fn append_streaming_edit(&self,progress:&mut StreamingEdit,plain:&[u8])->Result<(),String>{
        if !self.write || progress.edit.namespace!=self.namespace || progress.salt!=self.manifest.logical.salt{return Err("shared upload context changed; restart its checkpoint".into());}
        let want=progress.total.checked_sub(progress.size).ok_or("invalid shared upload offset")?.min(CHUNK as u64) as usize;
        if plain.len()!=want || want==0{return Err("shared upload chunk length mismatch".into());}
        let id=crypto::chunk_id(&progress.salt,plain);let text=hex::encode(id);
        if progress.metadata_bytes.saturating_add(text.len()+8+2048)>MANIFEST_MAX{return Err("shared upload chunk index exceeds supported manifest capacity".into());}
        if !progress.chunks.contains_key(&text){
            let chunk=match self.manifest.chunks.get(&text).filter(|chunk|chunk.key.is_some()) {Some(chunk)=>chunk.clone(),None=>self.write_chunk(&id,plain)?};
            progress.metadata_bytes=progress.metadata_bytes.saturating_add(serde_json::to_vec(&chunk).map_err(err)?.len()+text.len()+8);
            progress.chunks.insert(text.clone(),chunk);
        }
        progress.metadata_bytes+=text.len()+4;progress.ids.push(text);progress.size+=plain.len() as u64;Ok(())
    }
    pub fn finish_streaming_edit(&mut self,progress:&StreamingEdit)->Result<String,String>{
        if !self.write || progress.edit.namespace!=self.namespace || progress.salt!=self.manifest.logical.salt || !progress.complete(){return Err("shared streaming edit is not complete in this namespace".into());}
        let edit=&progress.edit;
        let matches=|name:&str|self.manifest.logical.files.get(name).is_some_and(|file|file.size==progress.total && file.chunks==progress.ids);
        if matches(&edit.name){return Ok(edit.name.clone());}
        let name=if self.file_fingerprint(&edit.name)?==edit.base{edit.name.clone()}else{self.second_name(&edit.name,&edit.id,matches)};
        if matches(&name){return Ok(name);}
        if name!=edit.name && self.manifest.logical.files.contains_key(&name){return Err("the conflict filename is already occupied".into());}
        if !self.manifest.logical.files.contains_key(&name) && self.manifest.logical.files.len()>=MAX_FILES{return Err("this shared item contains too many files".into());}
        self.manifest.chunks.extend(progress.chunks.clone());
        self.manifest.logical.files.insert(name.clone(),File{size:progress.total,time:edit.time,chunks:progress.ids.clone()});
        self.manifest.entries.remove(&name);self.manifest.renamed.remove(&name);self.pending.insert(name.clone());Ok(name)
    }
}
