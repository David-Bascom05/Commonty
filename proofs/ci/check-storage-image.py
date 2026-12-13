#!/usr/bin/env python3
"""Check the actual installed storage boundary in each validated fleet image.

The reviewed VM exercises the candidate module. These checks additionally bind
its critical identities, executable paths and mounts to each produced image.
Unknown drop-ins or duplicate settings fail closed rather than being interpreted
with a partial approximation of systemd's merging rules.
"""
import argparse
import json
from pathlib import Path
import shlex


def unit(root, name):
    directory=root/'etc/systemd/system'
    path=directory/(name+'.service')
    if not path.is_file():raise ValueError('required storage service absent: '+name)
    dropins=[name+'.service.d','service.d']
    dropins.extend(name[:i+1]+'.service.d' for i,char in enumerate(name) if char=='-')
    if any((directory/path).exists() for path in dropins):raise ValueError('unreviewed storage service drop-ins: '+name)
    values={};section=''
    for line in path.read_text().splitlines():
        line=line.strip()
        if not line or line.startswith(('#',';')):continue
        if line.startswith('['):section=line;continue
        if '=' not in line or line.endswith('\\'):raise ValueError('unsupported unit syntax: '+name)
        key,value=line.split('=',1);key=(section,key)
        values.setdefault(key,[]).append(value)
    return values


def check(root, storage):
    def exact(values,key,expected,section='[Service]'):
        if values.get((section,key))!=[expected]:raise ValueError('unsafe storage service setting: '+key)
    ordinary=unit(root,'commonty-storage')
    authority=unit(root,'commonty-retention')
    custodian=unit(root,'commonty-retention-custodian')
    for values,user,executable in ((ordinary,'commonty-storage','commonty-storage-box serve'),
            (authority,'commonty-retention','commonty-retention serve'),
            (custodian,'root','commonty-retention custodian')):
        exact(values,'User',user)
        exact(values,'ExecStart',str(storage)+'/bin/'+executable)
        exact(values,'NoNewPrivileges','true')
    for values in (ordinary,authority):
        for key,value in {'ProtectSystem':'strict','ProtectHome':'true','PrivateTmp':'true','PrivateDevices':'true',
                          'RestrictNamespaces':'true','ProtectKernelModules':'true','ProtectKernelTunables':'true'}.items():
            exact(values,key,value)
    exact(authority,'CapabilityBoundingSet','')
    if ordinary.get(('[Service]','CapabilityBoundingSet')) not in ([''],['CAP_NET_BIND_SERVICE']):
        raise ValueError('ordinary storage has privileged capabilities')
    exact(custodian,'StateDirectory','commonty-retention-custodian')
    exact(custodian,'StateDirectoryMode','0700')
    exact(custodian,'Group','commonty-retention')
    config_path=root/'etc/commonty-storage/box.json'
    for values in (ordinary,authority,custodian):
        environments=[item for value in values.get(('[Service]','Environment'),[]) for item in shlex.split(value)]
        configs=[item.split('=',1)[1] for item in environments if item.startswith('COMMONTY_STORAGE_BOX_CONFIG=')]
        if len(configs)!=1 or Path(configs[0]).read_bytes()!=config_path.read_bytes():
            raise ValueError('service uses different storage configuration')
        if ('[Service]','EnvironmentFile') in values:raise ValueError('unreviewed storage environment override')
    if any('commonty-retention' in shlex.split(value) for value in ordinary.get(('[Service]','SupplementaryGroups'),[])):
        raise ValueError('ordinary storage joins retention authority group')
    config=json.loads(config_path.read_text())
    for key in ('retention_socket','retention_custodian_socket'):
        if not isinstance(config.get(key),str) or not config[key].startswith('/run/'):
            raise ValueError('independent retention sockets required')
    if config['retention_socket']==config['retention_custodian_socket']:raise ValueError('distinct retention sockets required')
    paths={config['data'],*config['disks']}
    inaccessible={p.lstrip('-') for value in ordinary.get(('[Service]','InaccessiblePaths'),[]) for p in shlex.split(value)}
    if not paths<=inaccessible:raise ValueError('ordinary storage can access committed roots')
    writable={p.lstrip('-') for value in ordinary.get(('[Service]','ReadWritePaths'),[]) for p in shlex.split(value)}
    if paths&writable:raise ValueError('ordinary storage can write committed roots')
    hidden={p.lstrip('-') for value in authority.get(('[Service]','InaccessiblePaths'),[]) for p in shlex.split(value)}
    for path in paths:
        current=Path(path)
        while True:
            if str(current/'.zfs') not in hidden:raise ValueError('retention daemon can access pre-migration snapshot keys')
            if current==current.parent:break
            current=current.parent


if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('root',type=Path);parser.add_argument('storage',type=Path)
    args=parser.parse_args();check(args.root,args.storage)
