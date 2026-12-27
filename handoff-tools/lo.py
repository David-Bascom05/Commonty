import fcntl,socket,struct
s=socket.socket();r=struct.pack('16sH14x',b'lo',0);f=struct.unpack('16sH14x',fcntl.ioctl(s,0x8913,r))[1];fcntl.ioctl(s,0x8914,struct.pack('16sH14x',b'lo',f|1))
