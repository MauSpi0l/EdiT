/* Minimal C ABI adapter for upstream ONNX Runtime 1.22.1.
 * Rust owns model bytes, input/output storage, decoding and scheduling.
 * No Python, graph rewriting, model-specific operators or static weight copies.
 */
#include <onnxruntime_c_api.h>
#include <stdlib.h>
#include <string.h>
#include <stdint.h>
#include <stdio.h>

typedef struct {
 const OrtApi *api; OrtEnv *env; OrtSession *session;
 OrtMemoryInfo *memory; OrtAllocator *allocator; char *input_name,*output_name;
 OrtValue *input,*output; float *input_ptr,*output_ptr;
} EditOrt;
static void failmsg(char *err,size_t n,const char *msg){if(err&&n){snprintf(err,n,"%s",msg?msg:"ORT error");}}
static int status(EditOrt *s,OrtStatus *st,char *err,size_t n){
 if(!st)return 1;failmsg(err,n,s->api->GetErrorMessage(st));s->api->ReleaseStatus(st);return 0;
}
void edit_ort_close(EditOrt *s){
 if(!s)return;const OrtApi *a=s->api;
 if(s->input)a->ReleaseValue(s->input);
 if(s->output)a->ReleaseValue(s->output);
 if(s->input_name)s->allocator->Free(s->allocator,s->input_name);
 if(s->output_name)s->allocator->Free(s->allocator,s->output_name);
 if(s->memory)a->ReleaseMemoryInfo(s->memory);
 if(s->session)a->ReleaseSession(s->session);
 if(s->env)a->ReleaseEnv(s->env);
 free(s);
}
#define TRY(expr) do {if(!status(s,(expr),err,n))goto bad;} while(0)
static int shape(EditOrt*s,int input,const int64_t *expected,size_t len,char*err,size_t n){
 OrtTypeInfo *info=NULL;const OrtTensorTypeAndShapeInfo *t=NULL;size_t count=0;int64_t dims[4];ONNXTensorElementDataType type;
 if(!status(s,input?s->api->SessionGetInputTypeInfo(s->session,0,&info):s->api->SessionGetOutputTypeInfo(s->session,0,&info),err,n))return 0;
 int ok=status(s,s->api->CastTypeInfoToTensorInfo(info,&t),err,n)&&t&&status(s,s->api->GetTensorElementType(t,&type),err,n)&&type==ONNX_TENSOR_ELEMENT_DATA_TYPE_FLOAT&&status(s,s->api->GetDimensionsCount(t,&count),err,n)&&count==len&&status(s,s->api->GetDimensions(t,dims,len),err,n);
 if(ok)for(size_t i=0;i<len;i++)if(dims[i]!=expected[i])ok=0;
 s->api->ReleaseTypeInfo(info);if(!ok)failmsg(err,n,"model tensor contract");return ok;
}
EditOrt *edit_ort_open(const uint8_t *model,size_t bytes,int threads,float *input,float *output,char *err,size_t n){
 if(!model||bytes==0||bytes>32u*1024u*1024u||!input||!output||(threads!=1&&threads!=2&&threads!=4)){failmsg(err,n,"invalid contract");return NULL;}
 const OrtApiBase *base=OrtGetApiBase();if(!base||strcmp(base->GetVersionString(),"1.22.1")!=0){failmsg(err,n,"ORT version must be 1.22.1");return NULL;}
 const OrtApi *api=base->GetApi(ORT_API_VERSION);if(!api){failmsg(err,n,"ORT API unavailable");return NULL;}
 EditOrt *s=calloc(1,sizeof(*s));if(!s){failmsg(err,n,"allocation");return NULL;}s->api=api;
 OrtSessionOptions *opts=NULL;size_t ni=0,no=0;int64_t inshape[]={1,3,416,416},outshape[]={1,3549,85};
 TRY(api->CreateEnv(ORT_LOGGING_LEVEL_WARNING,"edit-native",&s->env));
 TRY(api->CreateSessionOptions(&opts));
 TRY(api->SetIntraOpNumThreads(opts,threads));TRY(api->SetInterOpNumThreads(opts,1));
 TRY(api->SetSessionExecutionMode(opts,ORT_SEQUENTIAL));TRY(api->SetSessionGraphOptimizationLevel(opts,ORT_ENABLE_ALL));
 TRY(api->AddSessionConfigEntry(opts,"session.intra_op.allow_spinning","0"));
 TRY(api->CreateSessionFromArray(s->env,model,bytes,opts,&s->session));api->ReleaseSessionOptions(opts);opts=NULL;
 TRY(api->SessionGetInputCount(s->session,&ni));TRY(api->SessionGetOutputCount(s->session,&no));
 if(ni!=1||no!=1||!shape(s,1,inshape,4,err,n)||!shape(s,0,outshape,3,err,n)){failmsg(err,n,"model shape");goto bad;}
 TRY(api->GetAllocatorWithDefaultOptions(&s->allocator));
 TRY(api->SessionGetInputName(s->session,0,s->allocator,&s->input_name));TRY(api->SessionGetOutputName(s->session,0,s->allocator,&s->output_name));
 TRY(api->CreateCpuMemoryInfo(OrtArenaAllocator,OrtMemTypeDefault,&s->memory));
 TRY(api->CreateTensorWithDataAsOrtValue(s->memory,input,3u*416u*416u*sizeof(float),inshape,4,ONNX_TENSOR_ELEMENT_DATA_TYPE_FLOAT,&s->input));
 TRY(api->CreateTensorWithDataAsOrtValue(s->memory,output,3549u*85u*sizeof(float),outshape,3,ONNX_TENSOR_ELEMENT_DATA_TYPE_FLOAT,&s->output));
 s->input_ptr=input;s->output_ptr=output;return s;
bad:
 if(opts)api->ReleaseSessionOptions(opts);edit_ort_close(s);return NULL;
}
int edit_ort_run(EditOrt *s,char *err,size_t n){
 if(!s){failmsg(err,n,"session missing");return -1;}
 const char *in[]={s->input_name},*out[]={s->output_name};const OrtValue *v[]={s->input};OrtValue *o[]={s->output};
 if(!status(s,s->api->Run(s->session,NULL,in,v,1,out,1,o),err,n))return -2;
 if(o[0]!=s->output){if(o[0])s->api->ReleaseValue(o[0]);failmsg(err,n,"output replaced");return -3;}
 return 0;
}
