@echo off
rem FF: the folder of an LGPL shared build of FFmpeg 9.0 (include, lib, bin). Run from a prompt that has cl.
set L=/link /LIBPATH:%FF%\lib avcodec.lib avformat.lib avutil.lib avfilter.lib
cl /nologo /O2 /W3 /wd4996 /wd5105 /std:c11 /I%FF%\include dec.c /LD /Fe:dec.dll /Fo:dll.obj %L% || exit /b 1
cl /nologo /O2 /W3 /wd4996 /wd5105 /std:c11 /DHELPER /I%FF%\include dec.c /Fe:dec.exe /Fo:exe.obj %L% || exit /b 1
