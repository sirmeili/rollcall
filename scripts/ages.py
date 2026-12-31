import json,sys,tomllib,urllib.request,datetime,time
now=datetime.datetime.now(datetime.timezone.utc)
for p in tomllib.load(open(sys.argv[1],'rb'))['package']:
    if 'source' not in p: continue
    r=urllib.request.Request(f"https://crates.io/api/v1/crates/{p['name']}/{p['version']}",headers={'User-Agent':'generic-client'})
    v=json.load(urllib.request.urlopen(r))['version']
    age=now-datetime.datetime.fromisoformat(v['created_at'].replace('Z','+00:00'))
    q=json.dumps({"package":{"name":p['name'],"ecosystem":"crates.io"},"version":p['version']}).encode()
    osv=json.load(urllib.request.urlopen("https://api.osv.dev/v1/query",q)).get('vulns',[])
    print('YOUNG' if age.days<7 else 'ok   ',p['name'],p['version'],v['created_at'][:16],age.days,v['license'],[x['id'] for x in osv])
    time.sleep(.2)
