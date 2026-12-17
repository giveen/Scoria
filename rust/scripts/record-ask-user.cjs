'use strict';
const fs=require('node:fs'),path=require('node:path'),crypto=require('node:crypto');
const root=path.resolve(__dirname,'../..');
const {api,source,schemaSource,helpers,errors,schema,other}=require('../app/tests/support/ask-user.cjs').load(root);
const digest=text=>crypto.createHash('sha256').update(text).digest('hex');
fs.writeFileSync(path.join(root,'rust/assets/ask-user.json'),JSON.stringify({sources:{ask:digest(source),schema:digest(schemaSource),errors:digest(helpers)},limits:api.LIMITS,recommended:api.RECOMMENDED.source,other,skipped:api.report([],[]),schema,errors},null,2)+'\n');
