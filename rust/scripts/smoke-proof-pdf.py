#!/usr/bin/env python3
"""Compare actual Source PDF viewer with native proof facts/page/gate behavior."""
import base64,hashlib,importlib.util,io,json,os,pathlib,signal,subprocess
from PIL import Image
ROOT=pathlib.Path(__file__).resolve().parents[2]
OUTPUT=pathlib.Path(os.environ.get('SCORIA_PROOF_PDF_OUTPUT',ROOT/'rust/visual/native/plan-proof-pdf'));OUTPUT.mkdir(parents=True,exist_ok=True)
BINARY=pathlib.Path(os.environ.get('SCORIA_PROOF_PDF_BINARY',ROOT/'rust/app/target/debug/examples/proof-pdf-fixture'))
spec=importlib.util.spec_from_file_location('proof_pdf_capture',ROOT/'rust/scripts/capture-native.py');capture=importlib.util.module_from_spec(spec);spec.loader.exec_module(capture)
checks=[]
def check(name,condition,details=None):
    checks.append({'name':name,'passed':bool(condition),'details':details})
    if not condition:raise AssertionError(name+': '+str(details))
def make_pdf(text=True,pages=3,paragraphs=False,blank_middle=False):
    objects=[b'<< /Type /Catalog /Pages 2 0 R >>',f'<< /Type /Pages /Kids [{" ".join(str(4+2*n)+" 0 R" for n in range(pages))}] /Count {pages} >>'.encode(),b'<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>']
    for n in range(pages):
        page_text=text and not(blank_middle and n==1)
        words=f'BT /F1 18 Tf 30 150 Td (Owned PDF page {n+1}) Tj 0 -30 Td (Paragraph alpha) Tj 0 -20 Td (Paragraph beta) Tj 0 -45 Td (Paragraph gamma) Tj ET\n' if paragraphs else f'BT /F1 18 Tf 30 120 Td (Owned PDF page {n+1}) Tj ET\n'
        stream=f'{.2+n*.2} 0.4 0.7 rg 20 20 80 40 re f\n'+(words if page_text else '')
        objects += [f'<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /Resources << /Font << /F1 3 0 R >> >> /Contents {5+2*n} 0 R >>'.encode(),f'<< /Length {len(stream)} >>\nstream\n{stream}endstream'.encode()]
    pdf=b'%PDF-1.4\n';offsets=[]
    for n,obj in enumerate(objects):offsets.append(len(pdf));pdf+=f'{n+1} 0 obj\n'.encode()+obj+b'\nendobj\n'
    start=len(pdf);pdf+=f'xref\n0 {len(objects)+1}\n0000000000 65535 f \n'.encode()+b''.join(f'{offset:010} 00000 n \n'.encode() for offset in offsets)+f'trailer\n<< /Size {len(objects)+1} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n'.encode();return pdf
def execute(command,env,input=None,timeout=90):
    process=subprocess.Popen(command,env=env,stdin=subprocess.PIPE if input is not None else subprocess.DEVNULL,stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True,start_new_session=True)
    try:
        stdout,stderr=process.communicate(input=input,timeout=timeout);return process.returncode,stdout,stderr
    except BaseException:
        os.killpg(process.pid,signal.SIGKILL);process.wait();raise
def pictures(name,images):
    out=[]
    for n,image in enumerate(images):
        raw=base64.b64decode(image['url'].split(',',1)[1],validate=True);decoded=Image.open(io.BytesIO(raw));filename=f'{name}-{n+1}.jpg';(OUTPUT/filename).write_bytes(raw);out.append({'file':filename,'dimensions':list(decoded.size),'sha256':hashlib.sha256(raw).hexdigest(),'label':image.get('label')})
    return out
def main():
    results={}
    with capture.NativeCapture(BINARY,OUTPUT,software=True) as display:
        env=display.env.copy();env['HOME']=str(display.temporary/'home');env['XDG_CONFIG_HOME']=str(display.temporary/'config');pathlib.Path(env['HOME']).mkdir();pathlib.Path(env['XDG_CONFIG_HOME']).mkdir()
        for name,text,pages,paragraphs,blank_middle in [('text',True,3,False,False),('paragraphs',True,2,True,False),('blank-middle',True,3,False,True),('picture-only',False,2,False,False)]:
            owned=display.temporary/name;project=owned/'project';project.mkdir(parents=True);(owned/'private').mkdir();file=project/f'{name}.pdf';pdf=make_pdf(text,pages,paragraphs,blank_middle);file.write_bytes(pdf);(OUTPUT/file.name).write_bytes(pdf);(owned/'request.json').write_text(json.dumps({'file':file.name}))
            code,out,err=execute([str(display.binary)],env,json.dumps({'root':str(owned),'file':file.name}),timeout=80);check(name+' native gate fixture completed',code==0,err[-1000:]);native=json.loads(out);results[name]={'native':native}
            code,out,err=execute([str(ROOT/'node_modules/electron/dist/electron'),str(ROOT/'rust/scripts/proof-pdf-source.cjs'),str(owned),'--no-sandbox','--disable-gpu','--disable-dev-shm-usage','--force-device-scale-factor=1'],env,timeout=180);check(name+' actual Source viewer fixture completed',code==0,err[-1000:]);source=json.loads((owned/'source-result.json').read_text());results[name]['source']=source
            # Persist the observations before assertions so a real incompatibility remains reviewable.
            (OUTPUT/f'{name}-observation.json').write_text(json.dumps({'native':native,'source':source},indent=2))
            check(name+' actual Source study readable','error' not in source['study'],source['study'])
            check(name+' Source actual pages available','error' not in source['pages'],source['pages'])
            check(name+' both first gate observations refuse before closing',bool(native['rounds'][0].get('refuse')) and bool(source['rounds'][0].get('refuse')),[list(native['rounds'][0]),list(source['rounds'][0])])
            check(name+' Source native page counts',source['facts']['pages']==pages and source['study']['pages']==pages and source['pages']['count']==pages,source['facts'])
            if text:
                facts=native['observed'][0][0]['facts'];results[name]['exactFactsMatch']=facts==source['facts'];results[name]['textDifference']={'native':facts['text'],'source':source['facts']['text']}
                check(name+' native actual Source facts text and excerpt match',facts==source['facts'],[facts,source['facts']])
                check(name+' native Source PDF metadata and words match',{k:v for k,v in facts.items()if k not in ['text','excerpt']}=={k:v for k,v in source['facts'].items()if k not in ['text','excerpt']},[facts,source['facts']]);check(name+' all nonblank page text is present',all(f'Owned PDF page {p}' in facts['text'] for p in range(1,pages+1)if not(blank_middle and p==2)))
            else:check('picture-only Source has zero extracted words',source['facts']['words']==0 and source['study']['text']=='')
            check(name+' first gate description matches',native['rounds'][0]['refuse']==source['rounds'][0]['refuse'],[native['rounds'][0]['refuse'],source['rounds'][0]['refuse']])
            check(name+' second gate closes with same evidence',native['rounds'][1]==source['rounds'][1],[native['rounds'][1],source['rounds'][1]])
            native_images=native['rounds'][0].get('images',[]);source_images=source['rounds'][0].get('images',[]);check(name+' first two labeled pages match',[p['label'] for p in native_images]==[p['label'] for p in source_images]==[f'Page {p} of {file.name}' for p in [1,2]])
            results[name]['nativePictures']=pictures(name+'-native',native_images);results[name]['sourcePictures']=pictures(name+'-source',source_images)
        name='unreadable';owned=display.temporary/name;project=owned/'project';project.mkdir(parents=True);(owned/'private').mkdir();file=project/'unreadable.pdf';file.write_bytes(b'not a PDF despite the filename');(OUTPUT/file.name).write_bytes(file.read_bytes());(owned/'request.json').write_text(json.dumps({'file':file.name}))
        code,out,err=execute([str(display.binary)],env,json.dumps({'root':str(owned),'file':file.name}),timeout=80);check('unreadable native fixture completes',code==0,err[-1000:]);native=json.loads(out)
        code,out,err=execute([str(ROOT/'node_modules/electron/dist/electron'),str(ROOT/'rust/scripts/proof-pdf-source.cjs'),str(owned),'--no-sandbox','--disable-gpu','--disable-dev-shm-usage'],env,timeout=180);check('unreadable actual Source fixture completes',code==0,err[-1000:]);source=json.loads((owned/'source-result.json').read_text());results[name]={'native':native,'source':source,'gateMatches':native['rounds']==source['rounds']};(OUTPUT/'unreadable-observation.json').write_text(json.dumps(results[name],indent=2));check('unreadable Source reports unreadable facts',source['facts'].get('unreadable') is True,source['facts']);check('unreadable Source native first refusal and second evidence match',native['rounds']==source['rounds'],[native['rounds'],source['rounds']])
        return {'checks':checks,'results':results,'nativeBinarySha256':display.binary_sha256,'sourcePdfSha256':hashlib.sha256((ROOT/'desktop/pdf.js').read_bytes()).hexdigest(),'sourceProofSha256':hashlib.sha256((ROOT/'desktop/proof.js').read_bytes()).hexdigest(),'fullParity':False,'error':None}
try:report=main()
except Exception as error:report={'checks':checks,'fullParity':False,'error':repr(error)}
(OUTPUT/'report.json').write_text(json.dumps(report,indent=2)+'\n');print(json.dumps({'passed':sum(c['passed'] for c in checks),'checks':len(checks),'error':report['error']}));raise SystemExit(1 if report['error'] else 0)
