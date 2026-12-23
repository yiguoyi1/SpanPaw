@echo off
setlocal EnableExtensions DisableDelayedExpansion
pushd "%~dp0" || exit /b 1
set "rc=1"
if not exist ".\spanpaw.exe" goto missing
echo.
echo  SpanPaw    /    Find one HTTP failure in five local reads
echo  --------------------------------------------------------
echo  Read-only demo. Synthetic data from the examples folder.
echo.
echo  [1/5] Excel   Which web request failed?
.\spanpaw.exe query examples/traffic.xlsx --where "service = web" --where "status >= 500" --select request,status,source_line --compact || goto failed
echo.
echo  [2/5] ZIP     Read cells A22:D22 without extracting any files.
.\spanpaw.exe read examples/incident.zip --member reports/traffic.xlsx --cells A22:D22 --compact || goto failed
echo.
echo  [3/5] Slides  Which slide links request 20 to the log?
.\spanpaw.exe read examples/incident.pptx --slides 3 --compact || goto failed
echo.
echo  [4/5] JSONL   Check the original record on line 21.
.\spanpaw.exe read examples/traffic.jsonl --rows 21 --compact || goto failed
echo.
echo  [5/5] gzip    How many failures did each service have?
.\spanpaw.exe query examples/traffic.jsonl.gz --pointers --where "/http/status >= 500" --count-by service --compact || goto failed
echo.
echo  Next, open a terminal in this folder and try   .\spanpaw.exe --help
set "rc=0"
goto done
:missing
echo  Keep demo.cmd beside spanpaw.exe and the examples folder.
goto done
:failed
echo  One of the local reads failed. Check the message above.
:done
popd
if /i not "%~1"=="--no-pause" pause
exit /b %rc%
