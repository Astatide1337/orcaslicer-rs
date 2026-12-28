G90
G21
M82 ; use absolute distances for extrusion
G92 E0 ; reset extrusion distance
; MANUAL_TOOL_CHANGE T0 ; change extruder
G92 E0 ; reset extrusion distance
G1 X6.4124 Y16.0719 E.000001 ; move
M900 K0; Override pressure advance value
G1 F1023.868 ; speed;marker
G1 F1057.117 ; speed;marker
M106 S48 ; enable fan
M106 P2 S25 ; enable additional fan 
M106 P3 S25 ; enable exhaust fan 
G1 X-80.62 Y188.619 Z.129 E-80.62037
M109 S202 T2 ; set nozzle temperature and wait for it to be reached
M190 S62 ; set bed temperature and wait for it to be reached
M191 S42 ;set chamber_temperature and wait for it to be reached
M106 S48 ; enable fan
M106 P2 S25 ; enable additional fan 
M106 P3 S25 ; enable exhaust fan 
M109 S200 T0 ; set nozzle temperature and wait for it to be reached
M190 S60 ; set bed temperature and wait for it to be reached
M191 S40 ;set chamber_temperature and wait for it to be reached
G92 E0 ; reset extrusion distance
G1 F1176.615 ; speed;marker
G2 X-96.812 Y118.637 I.1 J-.2 E.38862 ; arc
G2 X121.309 Y-34.565 I.1 J-.2 E.38862 ; arc
G1 X-73.095 Y136.644 E.31551 ; move
; MANUAL_TOOL_CHANGE T1 ; change extruder
G92 E0 ; reset extrusion distance
G1 X-75.014 Y-44.536 E.47517 ; move
G1 F1189.699 ; speed;marker
G1 X-86.535 Y71.45 ; move
G1 X-146.322 Y89.488 E.47517 ; move
G10 ; retract
G1 X.583 Y-182.144 ; move
G1 X45.834 Y193.204 ; move
G1 X153.979 Y-61.475 Z0
G1 F1108.406 ; speed;marker
M900 K0.9402; Override pressure advance value
G92 E0 ; reset extrusion distance
G1 F959.71 ; speed;marker
M900 K5e-07; Override pressure advance value
G11 ; unretract
G92 E0 ; reset extrusion distance
G1 F868.489 ; speed;marker
G90
G21
M82 ; use absolute distances for extrusion
G92 E0 ; reset extrusion distance
T0 ; change extruder
G92 E0 ; reset extrusion distance
M900 K5e-07; Override pressure advance value
G1 X41.4765 Y-166.1243 Z.4292
G1 X-188.9819 Y102.4114 Z.4292 E-.969531 ; move
G1 X-109.7278 Y103.726 Z.4292 ; move
G1 E0 F1800 ;  ; unretract
G1 X-124.656 Y-.7863 Z.4292 ; move
G1 X-124.66 Y-.7786 Z.4292
G1 X19.3864 Y85.7801 Z.4292 ; arc
G1 X-185.1857 Y-152.0521 Z0
M106 S0 ; disable fan
M106 P2 S0 ; disable additional fan 
M106 P3 S0 ; disable exhaust fan 
M106 S48 ; enable fan
M106 P2 S25 ; enable additional fan 
M106 P3 S25 ; enable exhaust fan 
M900 K0.336; Override pressure advance value
M900 K0; Override pressure advance value
G1 E-.7 F1800 ; retract
G1 E.999338 F1800 ;  ; unretract
M106 S48 ; enable fan
M106 P2 S12 ; enable additional fan 
M106 P3 S12 ; enable exhaust fan 
G1 F1108.102 ; speed;marker
G1 F1114.882 ; speed;marker
M900 K0; Override pressure advance value
M106 S0 ; disable fan
M106 P2 S0 ; disable additional fan 
M106 P3 S0 ; disable exhaust fan 
M104 S202 ; set nozzle temperature
M140 S62 ; set bed temperature
M141 S42;set chamber_temperature
G1 X72.1251 Y16.6448 Z0 ; move
T2 ; change extruder
G92 E0 ; reset extrusion distance
G1 X-32.557 Y117.6559 Z0 ; move
G1 X118.9777 Y-118.8977 Z0
T1 ; change extruder
G92 E0 ; reset extrusion distance
G1 X-143.9641 Y-94.9135 Z0 ; move
G1 X123.4007 Y88.5425 Z0 ; move
G90
G21
M82 ; use absolute distances for extrusion
G92 E0 ; reset extrusion distance
T0 ; change extruder
G92 E0 ; reset extrusion distance
G1 X95.7566 Y-17.9015 Z0 ; move
G1 X-82.796 Y-141.765 Z0 E0 ; move
G1 F996.031 ; speed;marker
M106 S48 ; enable fan
M106 P2 S12 ; enable additional fan 
M106 P3 S12 ; enable exhaust fan 
G1 X178.61 Y-190.006 Z0 ; move
SET_PRESSURE_ADVANCE ADVANCE=5e-07 EXTRUDER=extruder1 ; Override pressure advance value
M106 S0 ; disable fan
M106 P2 S0 ; disable additional fan 
M106 P3 S0 ; disable exhaust fan 
M106 S48 ; enable fan
M106 P2 S25 ; enable additional fan 
M106 P3 S25 ; enable exhaust fan 
M109 S200 T0 ; set nozzle temperature and wait for it to be reached
M190 S60 ; set bed temperature and wait for it to be reached
M191 S40 ;set chamber_temperature and wait for it to be reached
G10 ; retract
G1 F821.371 ; speed;marker
SET_PRESSURE_ADVANCE ADVANCE=0 EXTRUDER=extruder1 ; Override pressure advance value
SET_PRESSURE_ADVANCE ADVANCE=0 ; Override pressure advance value
T1 ; change extruder
G92 E0 ; reset extrusion distance
T2 ; change extruder
G92 E0 ; reset extrusion distance
G1 X146.364 Y1.147 Z0 ; move
G1 F1005.626 ; speed;marker
G1 F874.888 ; speed;marker
G1 F1045.678 ; speed;marker
G1 F846.713 ; speed;marker
G10 ; retract
T2 ; change extruder
G92 E0 ; reset extrusion distance
G1 F1016.545 ; speed;marker
M106 S48 ; enable fan
M106 P2 S25 ; enable additional fan 
M106 P3 S25 ; enable exhaust fan 
G1 X58.844 Y-51.703 Z0 ; move
G1 X9.726 Y-110.96 Z0 ; move
G90
G21
M82 ; use absolute distances for extrusion
G92 E0 ; reset extrusion distance
; MANUAL_TOOL_CHANGE T0 ; change extruder
G92 E0 ; reset extrusion distance
G1 X-101.824 Y3.62 Z.449
G10 ; retract
; MANUAL_TOOL_CHANGE T2 ; change extruder
G92 E0 ; reset extrusion distance
G1 X-101.882 Y3.693 Z.449 E0
G1 X-101.964 Y3.736 Z.449 E0
G1 X-102.056 Y3.742 Z.449 E0
G1 X-102.143 Y3.71 Z.449 E0
G1 X-102.209 Y3.645 Z.449 E0
G1 X-102.244 Y3.559 Z.449 E0
G1 X-102.241 Y3.467 Z.449 E0
G1 X-102.201 Y3.384 Z.449 E0
G1 X-102.13 Y3.324 Z.449 E0
G1 X-102.041 Y3.298 Z.449 E0
G1 X-101.95 Y3.31 Z.449 E0
G1 X-101.871 Y3.358 Z.449 E0
G1 X-101.818 Y3.434 Z.449 E0
G1 X-101.8 Y3.525 Z.449 E0
G1 X112.413 Y103.614 Z.449 E0 ; arc
G1 F1126.929 ; speed;marker
G1 F991.613 ; speed;marker
; MANUAL_TOOL_CHANGE T1 ; change extruder
G92 E0 ; reset extrusion distance
G1 X112.436 Y103.534 Z.449 E.05106
G1 X112.428 Y103.451 Z.449 E.10212
G1 X112.39 Y103.377 Z.449 E.15318
G1 X112.327 Y103.321 Z.449 E.20424
G1 X112.249 Y103.293 Z.449 E.2553
G1 X112.166 Y103.295 Z.449 E.30636
G1 X112.089 Y103.328 Z.449 E.35742
G1 X-85.342 Y-34.033 Z.449 E.40849 ; arc
G1 X-129.543 Y191.003 Z.449 ; move
G10 ; retract
G1 F1003.174 ; speed;marker
G1 X138.086 Y-6.079 Z0 E5.48708
G1 X138.029 Y-6.007 Z0 E5.50715
G1 X137.95 Y-5.964 Z0 E5.52722
G1 X137.859 Y-5.957 Z0 E5.5473
G1 X137.773 Y-5.985 Z0 E5.56737
G1 X63.055 Y49.041 Z0 E5.58744 ; arc
G1 X63.002 Y49.11 Z0 E5.58744
G1 X62.927 Y49.153 Z0 E5.58744
G1 X62.842 Y49.165 Z0 E5.58744
G1 X62.758 Y49.143 Z0 E5.58744
G1 X62.689 Y49.09 Z0 E5.58744
G1 X62.645 Y49.016 Z0 E5.58744
G1 X62.632 Y48.93 Z0 E5.58744
G1 X62.653 Y48.846 Z0 E5.58744
G1 X62.704 Y48.777 Z0 E5.58744
G1 X62.778 Y48.732 Z0 E5.58744
G1 X62.864 Y48.718 Z0 E5.58744
G1 X144.581 Y-130.161 Z0 E5.58744 ; arc
M106 S0 ; disable fan
M106 P2 S0 ; disable additional fan 
M106 P3 S0 ; disable exhaust fan 
G1 X144.532 Y-130.096 Z0
G1 X144.462 Y-130.053 Z0
G1 X144.382 Y-130.038 Z0
G1 X144.302 Y-130.052 Z0
G1 X144.232 Y-130.095 Z0
G1 X144.182 Y-130.16 Z0
G1 X-73.506 Y-107.742 Z0 ; arc
M900 K5e-07 L1000 M10 ; Override pressure advance value
M900 K0 L1000 M10 ; Override pressure advance value
G1 X-113.931 Y-157.555 Z0 ; move
G1 X152.01 Y-131.717 Z0 E6.0162 ; move
G1 X-3.41 Y-182.141 Z0 ; move
G1 X-188.657 Y31.764 Z0 E6.0162 ; move
G1 X131.651 Y-145.141 Z0 ; move
M109 S201 T1 ; set nozzle temperature and wait for it to be reached
M190 S61 ; set bed temperature and wait for it to be reached
M191 S41 ;set chamber_temperature and wait for it to be reached
G1 X131.674 Y-145.224 Z0
G1 X131.663 Y-145.31 Z0
G1 X131.621 Y-145.385 Z0
G1 X131.553 Y-145.439 Z0
G1 X131.47 Y-145.463 Z0
G1 X131.384 Y-145.454 Z0
G1 X131.308 Y-145.413 Z0
G1 X131.253 Y-145.346 Z0
G1 X131.228 Y-145.263 Z0
G1 X131.236 Y-145.177 Z0
G1 X131.277 Y-145.1 Z0
G1 X20.958 Y55.923 Z0 ; arc
M900 K5e-07 L1000 M10 ; Override pressure advance value
G1 X-193.763 Y144.721 Z0 E6.0162 ; move
G1 X-193.739 Y144.632 Z0 E6.0162
G1 X-193.753 Y144.542 Z0 E6.0162
G1 X-193.802 Y144.465 Z0 E6.0162
G1 X-193.878 Y144.414 Z0 E6.0162
G1 X-198.307 Y-18.935 Z0 E6.0162 ; arc
G90
G21
M83 ; use relative distances for extrusion
; MANUAL_TOOL_CHANGE T0 ; change extruder
G1 X-100.758 Y-135.405
G1 F1001.785 ; speed;marker
G1 F875.437 ; speed;marker
G1 X75.524 Y-20.867 ; move
G2 X165.063 Y-70.569 I.1 J-.2 E.53254 ; arc
G10 S202 ; set nozzle temperature
M116 ; wait for temperature to be reached
M190 S62 ; set bed temperature and wait for it to be reached
M191 S42 ;set chamber_temperature and wait for it to be reached
G1 X28.209 Y26.865 ; move
M106 S48 ; enable fan
M106 P2 S25 ; enable additional fan 
M106 P3 S25 ; enable exhaust fan 
G10 S201 ; set nozzle temperature
M116 ; wait for temperature to be reached
M190 S61 ; set bed temperature and wait for it to be reached
M191 S41 ;set chamber_temperature and wait for it to be reached
G10 S200 ; set nozzle temperature
M116 ; wait for temperature to be reached
M190 S60 ; set bed temperature and wait for it to be reached
M191 S40 ;set chamber_temperature and wait for it to be reached
G1 X6.545 Y-82.086 E.75883 ; move
G1 E-.28 F1800 ; retract
G1 X-44.41 Y-191.659
G1 F928.253 ; speed;marker
M106 S48 ; enable fan
M106 P2 S12 ; enable additional fan 
M106 P3 S12 ; enable exhaust fan 
G1 E-.32221 F1800 ;  ; unretract
M106 S0 ; disable fan
M106 P2 S0 ; disable additional fan 
M106 P3 S0 ; disable exhaust fan 
G1 X-101.603 Y188.466
G2 X66.017 Y172.526 I.1 J-.2 E0 ; arc
G1 E-.7 F1800 ; retract
G1 E.713 F1800 ;  ; unretract
G1 X-115.302 Y-19.481 E0 ; move
G1 F1074.603 ; speed;marker
G1 X194.139 Y11.179 ; move
G1 X-161.114 Y127.532 ; move
; MANUAL_TOOL_CHANGE T1 ; change extruder
G1 F1058.773 ; speed;marker
G90
G21
M83 ; use relative distances for extrusion
; MANUAL_TOOL_CHANGE T0 ; change extruder
M900 K0.1032 L1000 M10 ; Override pressure advance value
G1 X-102.641 Y-155.218 Z0
G1 X185.692 Y-191.188 Z0 ; move
G1 F985.423 ; speed;marker
G1 X49.707 Y-73.838 Z0 ; move
G1 F832.518 ; speed;marker
; MANUAL_TOOL_CHANGE T0 ; change extruder
M106 S0 ; disable fan
M106 P2 S0 ; disable additional fan 
M106 P3 S0 ; disable exhaust fan 
G1 F1173.173 ; speed;marker
M900 K5e-07 L1000 M10 ; Override pressure advance value
G1 F1095.366 ; speed;marker
G10 S202 ; set nozzle temperature
M116 ; wait for temperature to be reached
M190 S62 ; set bed temperature and wait for it to be reached
M191 S42 ;set chamber_temperature and wait for it to be reached
G1 X184.524 Y-114.087 Z0 ; move
G1 X184.547 Y-114.172 Z0 E0
G1 X184.536 Y-114.259 Z0 E0
G1 X184.492 Y-114.335 Z0 E0
G1 X184.422 Y-114.388 Z0 E0
G1 X184.337 Y-114.41 Z0 E0
G1 X184.25 Y-114.398 Z0 E0
G1 X184.175 Y-114.354 Z0 E0
G1 X184.122 Y-114.283 Z0 E0
G1 X184.1 Y-114.198 Z0 E0
G1 X184.113 Y-114.111 Z0 E0
G1 X55.672 Y3.151 Z0 E0 ; arc
G1 X77.236 Y121.044 Z0 ; move
G1 X31.773 Y-15.909 Z0 E15.90934
G1 F1089.059 ; speed;marker
G1 X112.686 Y-180.842 Z0 E180.84208
G1 F1126.395 ; speed;marker
M106 S48 ; enable fan
M106 P2 S12 ; enable additional fan 
M106 P3 S12 ; enable exhaust fan 
M900 K5e-07 L1000 M10 ; Override pressure advance value
M900 K5e-07 L1000 M10 ; Override pressure advance value
M106 S48 ; enable fan
M106 P2 S12 ; enable additional fan 
M106 P3 S12 ; enable exhaust fan 
G1 X-136.031 Y151.978 Z-.673 E-151.97806
M900 K5e-07 L1000 M10 ; Override pressure advance value
G1 X172.955 Y189.015 Z-.673 E.39394 ; move
G90
G21
M82 ; use absolute distances for extrusion
G92 E0 ; reset extrusion distance
T0 ; change extruder
G92 E0 ; reset extrusion distance
G1 X67.459 Y14.692 Z.307
T0 ; change extruder
G92 E0 ; reset extrusion distance
M109 S200 T0 ; set nozzle temperature and wait for it to be reached
M190 S60 ; set bed temperature and wait for it to be reached
M106 P2 S255 
M191 S40 ;set chamber_temperature and wait for it to be reached
M106 P2 S0 
G10 ; retract
G11 ; unretract
G92 E0 ; reset extrusion distance
M106 S0 ; disable fan
M106 P2 S0 ; disable additional fan 
M106 P3 S0 ; disable exhaust fan 
G1 X-191.555 Y153.774 Z0
G1 F993.417 ; speed;marker
G1 X179.634 Y-43.427 Z0
T2 ; change extruder
G92 E0 ; reset extrusion distance
G1 X179.657 Y-43.508 Z0 E-.05449
G1 X179.648 Y-43.592 Z0 E-.10898
G1 X179.609 Y-43.667 Z0 E-.16348
G1 X179.545 Y-43.721 Z0 E-.21797
G1 X179.465 Y-43.748 Z0 E-.27246
G1 X179.381 Y-43.744 Z0 E-.32695
G1 X179.305 Y-43.709 Z0 E-.38145
G1 X40.155 Y-133.336 Z0 E-.43594 ; arc
G1 X-140.195 Y-28.79 Z0 ; move
G1 X-57.15 Y99.577 Z0 E-.43594 ; move
G1 X9.486 Y171.82 Z0 E-.42753 ; move
G92 E0 ; reset extrusion distance
M233 X0 Y0 ; Override pressure advance value
G10 ; retract
M106 S0 ; disable fan
M106 P2 S0 ; disable additional fan 
M106 P3 S0 ; disable exhaust fan 
M106 S48 ; enable fan
M106 P2 S25 ; enable additional fan 
M106 P3 S25 ; enable exhaust fan 
G1 X-61.373 Y-40.74 Z0 E-.36077 ; move
G92 E0 ; reset extrusion distance
G11 ; unretract
G92 E0 ; reset extrusion distance
G1 X134.91 Y27.463 Z0 E0 ; move
M106 S48 ; enable fan
M106 P2 S25 ; enable additional fan 
M106 P3 S25 ; enable exhaust fan 
G1 X180.901 Y181.146 Z0 E0 ; move
G1 X-161.866 Y166.987 Z0
G1 F1094.126 ; speed;marker
G1 X-156.647 Y178.91 Z0 E0 ; move
G1 F1070.066 ; speed;marker
G1 F1012.996 ; speed;marker
G1 X26.153 Y116.466 Z0 E0 ; move
G90
G21
M83 ; use relative distances for extrusion
M1020 S0 H-1 ; change extruder
G3 X73.297 Y-.7279 I.1 J-.2 E-.108251 ; arc
M106 S48 ; enable fan
M106 P2 S12 ; enable additional fan 
M106 P3 S12 ; enable exhaust fan 
M900 K0 L1000 M10 ; Override pressure advance value
G1 X-98.8827 Y45.2294 ; move
M900 K0.2269 L1000 M10 ; Override pressure advance value
G1 X-83.433 Y12.5441 ; move
G1 F1023.194 ; speed;marker
M1020 S0 H-1 ; change extruder
G1 X115.6796 Y80.9099 ; move
M106 S0 ; disable fan
M106 P2 S0 ; disable additional fan 
M106 P3 S0 ; disable exhaust fan 
G10 ; retract
G1 F1026.503 ; speed;marker
M106 S0 ; disable fan
M106 P2 S0 ; disable additional fan 
M106 P3 S0 ; disable exhaust fan 
G1 F964.067 ; speed;marker
G1 X-35.336 Y165.923 ; move
G3 X177.803 Y164.379 I.1 J-.2 E0 ; arc
M106 S0 ; disable fan
M106 P2 S0 ; disable additional fan 
M106 P3 S0 ; disable exhaust fan 
G1 X5.383 Y-98.1 ; move
G1 X-130.664 Y-11.264 E-.47812 ; move
M106 S48 ; enable fan
M106 P2 S12 ; enable additional fan 
M106 P3 S12 ; enable exhaust fan 
G1 X173.39 Y-123.06 ; move
M1020 S2 H-1 ; change extruder
G1 F923.47 ; speed;marker
G3 X-195.46 Y-154.675 I.1 J-.2 E0 ; arc
G1 X-142.427 Y-176.051 E0 ; move
M1020 S2 H-1 ; change extruder
G1 F1001.887 ; speed;marker
G10 ; retract
G1 X127.745 Y-174.426 ; move
G1 X-74.074 Y-43.403 ; move
G90
G21
M82 ; use absolute distances for extrusion
G92 E0 ; reset extrusion distance
T0 ; change extruder
G92 E0 ; reset extrusion distance
G1 X17.1871 Y149.0323 Z0 ; move
G1 F1037.402 ; speed;marker
M106 S48 ; enable fan
M106 P2 S12 ; enable additional fan 
M106 P3 S12 ; enable exhaust fan 
G1 X26.966 Y163.328 Z0 ; move
G1 X26.9101 Y163.3989 Z0 E0
G1 X26.8307 Y163.442 Z0 E0
G1 X26.7408 Y163.4502 Z0 E0
G1 X26.655 Y163.4221 Z0 E0
G1 X26.5872 Y163.3624 Z0 E0
G1 X26.5487 Y163.2807 Z0 E0
G1 X26.5455 Y163.1904 Z0 E0
G1 X26.5784 Y163.1063 Z0 E0
G1 X26.6418 Y163.042 Z0 E0
G1 X-2.5806 Y3.8472 Z0 E.000001 ; arc
G1 F865.58 ; speed;marker
G1 F1194.174 ; speed;marker
G1 X-3.0711 Y132.0526 Z0 ; move
G1 F1130.868 ; speed;marker
T2 ; change extruder
G92 E0 ; reset extrusion distance
G1 F955.268 ; speed;marker
G1 X54.1872 Y99.6599 Z0 ; move
G1 F917.601 ; speed;marker
G1 X54.2089 Y99.5887 Z0 E0
G1 X54.2061 Y99.5143 Z0 E0
G1 X54.179 Y99.445 Z0 E0
G1 X194.0499 Y-67.8942 Z0 E.000001 ; arc
G10 ; retract
M104 S200 T0 ; set nozzle temperature
M140 S60 ; set bed temperature
M141 S40;set chamber_temperature
G1 F1117.945 ; speed;marker
G1 X109.3363 Y-153.9604 Z0
G11 ; unretract
G92 E0 ; reset extrusion distance
G1 X178.2797 Y-169.154 Z0 E.011377 ; move
G1 F1119.429 ; speed;marker
T0 ; change extruder
G92 E0 ; reset extrusion distance
T0 ; change extruder
G92 E0 ; reset extrusion distance
G1 X70.3837 Y-178.4796 Z0 ; move
M109 S201 T1 ; set nozzle temperature and wait for it to be reached
M190 S61 ; set bed temperature and wait for it to be reached
M106 P2 S255 
M191 S41 ;set chamber_temperature and wait for it to be reached
M106 P2 S0 
G1 F907.386 ; speed;marker
G10 ; retract
G1 X70.4067 Y-178.5635 Z0 E-.915664
G1 X70.396 Y-178.6499 Z0 E-.831328
G1 X70.3531 Y-178.7256 Z0 E-.746992
G1 X70.2846 Y-178.7792 Z0 E-.662656
G1 X70.2008 Y-178.8026 Z0 E-.578321
G1 X70.1144 Y-178.7922 Z0 E-.493985
G1 X70.0385 Y-178.7496 Z0 E-.409649
G1 X69.9846 Y-178.6813 Z0 E-.325313
G1 X69.9608 Y-178.5976 Z0 E-.240977
G1 X69.9708 Y-178.5112 Z0 E-.156641
G1 X-177.7777 Y31.4044 Z0 E-.072305 ; arc
G90
G21
M83 ; use relative distances for extrusion
; MANUAL_TOOL_CHANGE T0 ; change extruder
G1 X38.9606 Y160.2282
M106 S48 ; enable fan
M106 P2 S12 ; enable additional fan 
M106 P3 S12 ; enable exhaust fan 
M104 S200 T0 ; set nozzle temperature
M140 S60 ; set bed temperature
M141 S40;set chamber_temperature
M900 K0 L1000 M10 ; Override pressure advance value
G1 F1049.811 ; speed;marker
M104 S202 T2 ; set nozzle temperature
M140 S62 ; set bed temperature
M141 S42;set chamber_temperature
M900 K0.6583 L1000 M10 ; Override pressure advance value
; MANUAL_TOOL_CHANGE T0 ; change extruder
G3 X-33.25 Y47.331 I.1 J-.2 E0 ; arc
; MANUAL_TOOL_CHANGE T2 ; change extruder
M900 K0.3684 L1000 M10 ; Override pressure advance value
G1 X-188.356 Y165.033 ; move
; MANUAL_TOOL_CHANGE T1 ; change extruder
G1 X69.613 Y103.81 ; move
G1 F1039.918 ; speed;marker
G1 F841.898 ; speed;marker
G1 E-.4 F1800 ; retract
M900 K0.009465 L1000 M10 ; Override pressure advance value
M109 S200 T0 ; set nozzle temperature and wait for it to be reached
M190 S60 ; set bed temperature and wait for it to be reached
M191 S40 ;set chamber_temperature and wait for it to be reached
M104 S201 T1 ; set nozzle temperature
M140 S61 ; set bed temperature
M141 S41;set chamber_temperature
G1 X-58.3749 Y170.9288 ; move
G1 F948.831 ; speed;marker
G1 X64.2641 Y36.9505 ; move
G1 F958.81 ; speed;marker
G1 X104.0645 Y-178.8596 E104.064522
G1 E.405201 F1800 ;  ; unretract
M104 S200 T0 ; set nozzle temperature
M140 S60 ; set bed temperature
M141 S40;set chamber_temperature
; MANUAL_TOOL_CHANGE T0 ; change extruder
G90
G21
M82 ; use absolute distances for extrusion
G92 E0 ; reset extrusion distance
; MANUAL_TOOL_CHANGE T0 ; change extruder
G92 E0 ; reset extrusion distance
M109 S200 ; set nozzle temperature and wait for it to be reached
M190 S60 ; set bed temperature and wait for it to be reached
M106 P2 S255 
M191 S40 ;set chamber_temperature and wait for it to be reached
M106 P2 S0 
G1 X-88.2618 Y63.6515 Z.2493
G1 X-147.3128 Y-40.0703 ; move
M109 S202 ; set nozzle temperature and wait for it to be reached
M190 S62 ; set bed temperature and wait for it to be reached
M106 P2 S255 
M191 S42 ;set chamber_temperature and wait for it to be reached
M106 P2 S0 
G1 X29.0724 Y110.1263 E.000001 ; move
G1 X-53.6858 Y-54.7241 E-.174949 ; move
G92 E0 ; reset extrusion distance
G1 X-151.3028 Y151.7102 ; move
G1 F885.1 ; speed;marker
M106 S0 ; disable fan
M106 P2 S0 ; disable additional fan 
M106 P3 S0 ; disable exhaust fan 
G1 F846.196 ; speed;marker
G2 X-154.18 Y131.725 I.1 J-.2 E0 ; arc
G1 F1182.163 ; speed;marker
G1 X126.592 Y193.941 E0 ; move
G10 ; retract
M900 K0.1246; Override pressure advance value
G1 X48.077 Y49.969 ; move
G1 F956.907 ; speed;marker
M104 S201 ; set nozzle temperature
M140 S61 ; set bed temperature
M141 S41;set chamber_temperature
G1 X52.034 Y57.03 ; move
G3 X86.221 Y-159.091 I.1 J-.2 E-.82505 ; arc
G1 F1122.61 ; speed;marker
G1 X-198.534 Y-192.55 ; move
M106 S48 ; enable fan
M106 P2 S12 ; enable additional fan 
M106 P3 S12 ; enable exhaust fan 
G11 ; unretract
G92 E0 ; reset extrusion distance
G3 X31.857 Y-130.397 I.1 J-.2 E-.05238 ; arc
; MANUAL_TOOL_CHANGE T1 ; change extruder
G92 E0 ; reset extrusion distance
G1 F811.752 ; speed;marker
; MANUAL_TOOL_CHANGE T2 ; change extruder
G92 E0 ; reset extrusion distance
G90
G21
M82 ; use absolute distances for extrusion
G92 E0 ; reset extrusion distance
; MANUAL_TOOL_CHANGE T0 ; change extruder
G92 E0 ; reset extrusion distance
G1 X-46.691 Y82.0748 Z0 ; move
G10 ; retract
G1 X102.3275 Y-123.2377 Z0 ; move
G1 X42.2204 Y109.7276 Z0 ; move
M900 K5e-07 L1000 M10 ; Override pressure advance value
G1 X173.0966 Y130.8339 Z-.1275
M900 K5e-07 L1000 M10 ; Override pressure advance value
G1 X173.1198 Y130.7475 Z-.1275
G1 X173.1073 Y130.6589 Z-.1275
G1 X173.061 Y130.5823 Z-.1275
G1 X172.9884 Y130.53 Z-.1275
G1 X172.9011 Y130.5103 Z-.1275
G1 X172.8131 Y130.5265 Z-.1275
G1 X172.7385 Y130.5758 Z-.1275
G1 X172.6892 Y130.6505 Z-.1275
G1 X-73.9926 Y135.7818 Z-.1275 ; arc
; MANUAL_TOOL_CHANGE T0 ; change extruder
G92 E0 ; reset extrusion distance
; MANUAL_TOOL_CHANGE T2 ; change extruder
G92 E0 ; reset extrusion distance
G10 ; retract
M106 S48 ; enable fan
M106 P2 S12 ; enable additional fan 
M106 P3 S12 ; enable exhaust fan 
G1 X158.5113 Y-72.5602 Z-.1275 ; move
G1 X158.4977 Y-72.5367 Z-.1275
G1 X170.2112 Y-62.4978 Z-.1275 ; arc
G1 X4.1591 Y2.5074 Z-.1275 E-1 ; move
; MANUAL_TOOL_CHANGE T2 ; change extruder
G92 E0 ; reset extrusion distance
G1 X195.3004 Y31.4187 Z-.9487
G1 F945.765 ; speed;marker
; MANUAL_TOOL_CHANGE T2 ; change extruder
G92 E0 ; reset extrusion distance
G1 X-52.9474 Y31.8786 Z-.9487 E.000001 ; move
M106 S48 ; enable fan
M106 P2 S25 ; enable additional fan 
M106 P3 S25 ; enable exhaust fan 
G1 F1198.015 ; speed;marker
G1 X-189.7542 Y-23.9073 Z-.9487 ; move
G1 X-178.5035 Y99.137 Z-.9487 ; move
M109 S202 ; set nozzle temperature and wait for it to be reached
M190 S62 ; set bed temperature and wait for it to be reached
M106 P2 S255 
M191 S42 ;set chamber_temperature and wait for it to be reached
M106 P2 S0 
M106 S48 ; enable fan
M106 P2 S25 ; enable additional fan 
M106 P3 S25 ; enable exhaust fan 
G1 F1190.668 ; speed;marker
G1 X139.0878 Y107.435 Z-.9487 ; move
G1 X-178.9459 Y197.8293 Z.9859
; MANUAL_TOOL_CHANGE T1 ; change extruder
G92 E0 ; reset extrusion distance
G90
G21
M83 ; use relative distances for extrusion
T0 ; change extruder
T2 ; change extruder
G1 X-.0422 Y.0585 Z0 E.021023
G1 X-.1009 Y.1004 Z0 E.021023
G1 X-.1699 Y.1216 Z0 E.021023
G1 X-36.8853 Y191.9406 Z0 E.021023 ; arc
M900 K0; Override pressure advance value
M106 S48 ; enable fan
M106 P2 S25 ; enable additional fan 
M106 P3 S25 ; enable exhaust fan 
M106 S48 ; enable fan
M106 P2 S12 ; enable additional fan 
M106 P3 S12 ; enable exhaust fan 
M104 S202 ; set nozzle temperature
M140 S62 ; set bed temperature
M141 S42;set chamber_temperature
T2 ; change extruder
G10 ; retract
G11 ; unretract
M106 S48 ; enable fan
M106 P2 S25 ; enable additional fan 
M106 P3 S25 ; enable exhaust fan 
M900 K0; Override pressure advance value
G1 X-95.2522 Y-11.7464 Z0 E.000001 ; move
M900 K5e-07; Override pressure advance value
G1 F1059.928 ; speed;marker
M900 K0; Override pressure advance value
G10 ; retract
G1 X100.7477 Y-90.2805 Z0
M104 S200 ; set nozzle temperature
M140 S60 ; set bed temperature
M141 S40;set chamber_temperature
G1 X-33.6878 Y108.1802 Z0
G1 X104.3934 Y-134.4968 Z0 E134.496841
T0 ; change extruder
G1 X101.8447 Y14.7736 Z0 ; move
G10 ; retract
M900 K0; Override pressure advance value
G1 X79.2625 Y-177.4912 Z0 E177.491184
T1 ; change extruder
G1 X148.3481 Y6.8698 Z0 E-6.869806
G1 F825.229 ; speed;marker
G11 ; unretract
G1 F1113.164 ; speed;marker
G10 ; retract
G90
G21
M82 ; use absolute distances for extrusion
G92 E0 ; reset extrusion distance
T0 ; change extruder
G92 E0 ; reset extrusion distance
G1 E-.72179 F1800 ; retract
G1 E.013 F1800 ;  ; unretract
M104 S200 ; set nozzle temperature
M116 ; wait for temperature to be reached
M190 S60 ; set bed temperature and wait for it to be reached
M106 P2 S255 
M191 S40 ;set chamber_temperature and wait for it to be reached
M106 P2 S0 
G1 E-.267 F1800 ; retract
G1 X-119.94 Y-68.066 Z0 ; move
M104 S202 ; set nozzle temperature
M116 ; wait for temperature to be reached
M190 S62 ; set bed temperature and wait for it to be reached
M106 P2 S255 
M191 S42 ;set chamber_temperature and wait for it to be reached
M106 P2 S0 
M900 K0; Override pressure advance value
G1 X-59.077 Y97.251 Z0 ; move
M106 S48 ; enable fan
M106 P2 S12 ; enable additional fan 
M106 P3 S12 ; enable exhaust fan 
G1 X150.81 Y-183.208 Z0 E182.94112
G1 E183.22632 F1800 ;  ; unretract
G1 X13.337 Y-121.917 Z0 ; move
T0 ; change extruder
G92 E0 ; reset extrusion distance
M900 K0; Override pressure advance value
G1 F874.463 ; speed;marker
G1 F1050.894 ; speed;marker
G1 X125.315 Y-170.613 Z0 ; move
M104 S202 ; set nozzle temperature
M116 ; wait for temperature to be reached
M106 P2 S255 
M191 S42 ;set chamber_temperature and wait for it to be reached
M106 P2 S0 
G1 F877.263 ; speed;marker
G1 F879.045 ; speed;marker
G1 X8.208 Y173.639 Z0 E.36186 ; move
M104 S200 ; set nozzle temperature
M116 ; wait for temperature to be reached
M190 S60 ; set bed temperature and wait for it to be reached
M106 P2 S255 
M191 S40 ;set chamber_temperature and wait for it to be reached
M106 P2 S0 
G1 E.08186 F1800 ; retract
G1 X125.804 Y-110.341 Z0 ; move
G1 E.36706 F1800 ;  ; unretract
M900 K0; Override pressure advance value
G92 E0 ; reset extrusion distance
G1 F1081.499 ; speed;marker
G1 E-.97809 F1800 ; retract
G1 X125.827 Y-110.432 Z0 E-.97809
G1 X125.811 Y-110.524 Z0 E-.97809
G1 X125.759 Y-110.602 Z0 E-.97809
G1 X125.679 Y-110.651 Z0 E-.97809
G1 X125.586 Y-110.664 Z0 E-.97809
G1 X125.496 Y-110.636 Z0 E-.97809
G1 X125.425 Y-110.575 Z0 E-.97809
G1 X125.386 Y-110.489 Z0 E-.97809
G1 X125.385 Y-110.395 Z0 E-.97809
G1 X125.423 Y-110.309 Z0 E-.97809
G1 X-17.806 Y140.2 Z0 E-.97809 ; arc
M106 S0 ; disable fan
M106 P2 S0 ; disable additional fan 
M106 P3 S0 ; disable exhaust fan 
G1 F1095.231 ; speed;marker
; MANUAL_TOOL_CHANGE T0 ; change extruder
M101 ; extruder on
G1 X-66.45 Y171.871 Z0 ; move
G1 X158.654 Y35.719 Z0 E0 ; move
G1 X158.606 Y35.783 Z0 E-.17472
G1 X158.537 Y35.826 Z0 E-.17472
G1 X158.458 Y35.842 Z0 E-.17472
G1 X158.378 Y35.829 Z0 E-.17472
G1 X59.801 Y149.791 Z0 E-.17472 ; arc
G1 X59.743 Y149.864 Z0 E0
G1 X59.66 Y149.907 Z0 E0
G1 X59.566 Y149.912 Z0 E0
G1 X59.479 Y149.878 Z0 E0
G1 X59.413 Y149.812 Z0 E0
G1 X59.38 Y149.724 Z0 E0
G1 X59.386 Y149.631 Z0 E0
G1 X59.43 Y149.548 Z0 E0
G1 X-89.941 Y-156.592 Z0 E0 ; arc
G10 ; retract
M103 ; extruder off
G1 X-190.917 Y-107.176 Z0 ; move
M73 P98 ; update progress
M190 S62 ; set bed temperature and wait for it to be reached
M106 P2 S255 
M191 S42 ;set chamber_temperature and wait for it to be reached
M106 P2 S0 
G1 F1161.075 ; speed;marker
M127 ; disable fan
M106 P2 S0 ; disable additional fan 
M106 P3 S0 ; disable exhaust fan 
M103 ; extruder off
; MANUAL_TOOL_CHANGE T0 ; change extruder
G1 F1005.911 ; speed;marker
M190 S61 ; set bed temperature and wait for it to be reached
M106 P2 S255 
M191 S41 ;set chamber_temperature and wait for it to be reached
M106 P2 S0 
M73 P99 ; update progress
M900 K0; Override pressure advance value
M73 P99 ; update progress
M103 ; extruder off
G1 X-34.585 Y-152.216 Z0 ; move
; MANUAL_TOOL_CHANGE T2 ; change extruder
M101 ; extruder on
M101 ; extruder on
M127 ; disable fan
M106 P2 S0 ; disable additional fan 
M106 P3 S0 ; disable exhaust fan 
G1 F1171.341 ; speed;marker
M104 S200 ; set nozzle temperature
M140 S60 ; set bed temperature
M141 S40;set chamber_temperature
M900 K0; Override pressure advance value
M104 S202 ; set nozzle temperature
M140 S62 ; set bed temperature
M141 S42;set chamber_temperature
G1 X35.304 Y-106.413 Z0 ; move
G1 F925.731 ; speed;marker
M101 ; extruder on
; MANUAL_TOOL_CHANGE T0 ; change extruder
G1 X115.739 Y-175.764
M104 S201 ; set nozzle temperature
M140 S61 ; set bed temperature
M141 S41;set chamber_temperature
M127 ; disable fan
M106 P2 S0 ; disable additional fan 
M106 P3 S0 ; disable exhaust fan 
G1 X158.377 Y100.751 E-.72743 ; move
G1 F1151.149 ; speed;marker
M73 P99 ; update progress
G1 X96.79 Y-63.792 E.04528 ; move
G3 X110.953 Y-186.513 I.1 J-.2 E.15817 ; arc
G1 F1071.288 ; speed;marker
G1 F976.86 ; speed;marker
G1 X-121.695 Y121.454 ; move
M73 P99 ; update progress
M103 ; extruder off
G1 X-69.873 Y-6.024 ; move
M127 ; disable fan
M106 P2 S0 ; disable additional fan 
M106 P3 S0 ; disable exhaust fan 
M126 ; enable fan
M106 P2 S25 ; enable additional fan 
M106 P3 S25 ; enable exhaust fan 
M103 ; extruder off
G1 X31.063 Y81.238 ; move
G1 X-20.095 Y-62.375 ; move
G1 X53.91 Y137.937 ; move
G3 X-63.08 Y-36.525 I.1 J-.2 E.23792 ; arc
G2 X185.583 Y-52.73 I.1 J-.2 E.23793 ; arc
M103 ; extruder off
M190 S60 ; set bed temperature and wait for it to be reached
M106 P2 S255 
M191 S40 ;set chamber_temperature and wait for it to be reached
M106 P2 S0 
M103 ; extruder off
M73 P100 ; update progress
G1 X97.157 Y111.519 ; move
G1 F1198.915 ; speed;marker
G1 X196.025 Y-144.563
G90
G21
M1020 S0 H-1 ; change extruder
G1 X112.2693 Y-119.7615 Z0 ; move
M104 S201 T1 ; set nozzle temperature
M140 S61 ; set bed temperature
M141 S41;set chamber_temperature
G1 X-66.716 Y-48.4927 Z0 ; move
G1 X-123.581 Y-143.4974 Z0
M126 ; enable fan
M106 P2 S12 ; enable additional fan 
M106 P3 S12 ; enable exhaust fan 
G10 ; retract
G1 X114.5686 Y141.626 Z0 ; move
M900 K0 L1000 M10 ; Override pressure advance value
G1 X68.8836 Y-133.1772 Z-.2161
G1 X41.4066 Y142.5773 Z-.2161 E-1 ; move
G1 X-90.3349 Y-65.7221 Z-.2161 E-1.598276 ; move
G1 X-108.6551 Y-165.573 Z-.2161 E-1.598276 ; move
M104 S200 T0 ; set nozzle temperature
M140 S60 ; set bed temperature
M141 S40;set chamber_temperature
M190 S61 ; set bed temperature and wait for it to be reached
M191 S41 ;set chamber_temperature and wait for it to be reached
M73 P99 ; update progress
M104 S200 T0 ; set nozzle temperature
M140 S60 ; set bed temperature
M141 S40;set chamber_temperature
G1 X48.5764 Y152.4115 Z-.2161 ; move
G1 F974.779 ; speed;marker
G1 X48.5998 Y152.321 Z-.2161 E-1.598275
G1 X48.5842 Y152.2289 Z-.2161 E-1.598275
G1 X48.5323 Y152.1511 Z-.2161 E-1.598275
G1 X48.4532 Y152.1014 Z-.2161 E-1.598275
G1 X48.3606 Y152.0884 Z-.2161 E-1.598275
G1 X-23.2486 Y18.6035 Z-.2161 E-1.598275 ; arc
G1 X-70.7698 Y128.8535 Z-.8138 E-130.451762
G1 X-58.9867 Y-126.6729 Z-.8138 ; move
M73 P99 ; update progress
G1 X-167.0322 Y87.7827 Z-.8138 E-130.560348 ; move
M104 S202 T2 ; set nozzle temperature
M140 S62 ; set bed temperature
M141 S42;set chamber_temperature
M104 S202 T2 ; set nozzle temperature
M141 S42;set chamber_temperature
M190 S60 ; set bed temperature and wait for it to be reached
M191 S40 ;set chamber_temperature and wait for it to be reached
G1 X180.4232 Y38.0088 Z-.8138 ; move
G1 X10.8902 Y-66.9437 Z-.8138 E-130.560347 ; move
G90
G21
; MANUAL_TOOL_CHANGE T0 ; change extruder
M73 P99 ; update progress
G1 X-50.347 Y47.929 ; move
G1 X87.694 Y33.55 ; move
G1 X-50.563 Y-131.067 E.95591 ; move
G1 F869.755 ; speed;marker
G1 F1026.61 ; speed;marker
G2 X26.433 Y114.845 I.1 J-.2 E.95591 ; arc
G1 X158.229 Y102.016 ; move
; MANUAL_TOOL_CHANGE T1 ; change extruder
G1 X27.446 Y74.152 ; move
G1 E.55591 F1800 ; retract
M190 S62 ; set bed temperature and wait for it to be reached
M106 P2 S255 
M191 S42 ;set chamber_temperature and wait for it to be reached
M106 P2 S0 
M104 S200 ; set nozzle temperature
M140 S60 ; set bed temperature
M141 S40;set chamber_temperature
G2 X4.693 Y28.58 I.1 J-.2 E1.26292 ; arc
G1 E1.66812 F1800 ;  ; unretract
G1 X-1.142 Y-183.182 ; move
G1 X49.74 Y-21.551 ; move
M73 P99 ; update progress
G1 X189.135 Y-146.282 ; move
G1 E1.26812 F1800 ; retract
G1 X-3.922 Y-89.031 ; move
G1 F801.459 ; speed;marker
M900 K0 L1000 M10 ; Override pressure advance value
; MANUAL_TOOL_CHANGE T0 ; change extruder
G90
G21
T0 ; change extruder
M900 K0; Override pressure advance value
G1 X-140.539 Y189.855 E-140.53916
T2 ; change extruder
M104 P201 ; set nozzle temperature
M140 S61 ; set bed temperature
M141 S41;set chamber_temperature
G1 X-17.996 Y189.725 E.74614 ; move
T2 ; change extruder
G1 X11.287 Y5.34 ; move
G1 X-35.751 Y-119.755 Z.823 E-35.00484
G1 X164.691 Y-170.586 Z0 E129.68584
G1 X-73.793 Y-17.795 E129.68584 ; move
G1 E165.44982 F1800 ;  ; unretract
G1 F987.151 ; speed;marker
T0 ; change extruder
G1 F961.089 ; speed;marker
M106 P48 ; enable fan
M106 P2 S12 ; enable additional fan 
M106 P3 S12 ; enable exhaust fan 
G1 X-140.258 Y47.218 E-140.53916 ; move
M106 S0 ; disable fan
M106 P2 S0 ; disable additional fan 
M106 P3 S0 ; disable exhaust fan 
G1 X-16.024 Y-36.605
T2 ; change extruder
G1 F847.962 ; speed;marker
G1 E164.74982 F1800 ; retract
G1 X-127.074 Y82.049
T1 ; change extruder
G1 F944.466 ; speed;marker
M109 P201 ; set nozzle temperature and wait for it to be reached
M190 S61 ; set bed temperature and wait for it to be reached
M191 S41 ;set chamber_temperature and wait for it to be reached
G90
G21
M1020 S0 H-1 ; change extruder
G1 F1166.388 ; speed;marker
M106 P48 ; enable fan
M106 P2 S12 ; enable additional fan 
M106 P3 S12 ; enable exhaust fan 
G1 X137.1208 Y39.5106
G3 X64.7769 Y1.9418 I.1 J-.2 E-.522884 ; arc
G1 X187.1772 Y35.6155 ; move
G1 X-109.3894 Y85.6437
G1 F801.457 ; speed;marker
G1 X-157.6971 Y-37.4513 ; move
G1 X-18.3943 Y-116.2316 ; move
G1 F1189.251 ; speed;marker
M109 P202 T2 ; set nozzle temperature and wait for it to be reached
M190 S62 ; set bed temperature and wait for it to be reached
M106 P2 S255 
M191 S42 ;set chamber_temperature and wait for it to be reached
M106 P2 S0 
M900 K5e-07 L1000 M10 ; Override pressure advance value
G1 X30.3084 Y-27.4256 E-.522884 ; move
M1020 S1 H-1 ; change extruder
M1020 S1 H-1 ; change extruder
G1 X38.944 Y170.975 ; move
M109 P202 T2 ; set nozzle temperature and wait for it to be reached
M106 P2 S255 
M191 S42 ;set chamber_temperature and wait for it to be reached
M106 P2 S0 
G1 X-8.624 Y-47.795 ; move
M106 P48 ; enable fan
M106 P2 S12 ; enable additional fan 
M106 P3 S12 ; enable exhaust fan 
M109 P201 T1 ; set nozzle temperature and wait for it to be reached
M190 S61 ; set bed temperature and wait for it to be reached
M106 P2 S255 
M191 S41 ;set chamber_temperature and wait for it to be reached
M106 P2 S0 
G1 F972.21 ; speed;marker
G1 X-84.916 Y77.436 ; move
G1 X185.741 Y-188.316 E0 ; move
G3 X152.561 Y162.098 I.1 J-.2 E.05408 ; arc
G2 X95.962 Y115.889 I.1 J-.2 E.05408 ; arc
G1 E-.10592 F1800 ; retract
G1 F1140.804 ; speed;marker
G1 F849.905 ; speed;marker
G1 X94.053 Y-78.91 ; move
G90
G21
M1020 S0 H-1 ; change extruder
G1 X-34.0183 Y137.0715 Z0 ; move
G1 X43.0778 Y186.797 Z0 ; move
M900 K0.2388 L1000 M10 ; Override pressure advance value
G1 F929.851 ; speed;marker
G1 F1131.999 ; speed;marker
G1 F909.091 ; speed;marker
G1 X-126.538 Y-5.678 Z0
M109 P200 ; set nozzle temperature and wait for it to be reached
M190 S60 ; set bed temperature and wait for it to be reached
M191 S40 ;set chamber_temperature and wait for it to be reached
M109 P200 ; set nozzle temperature and wait for it to be reached
M191 S40 ;set chamber_temperature and wait for it to be reached
G1 F973.452 ; speed;marker
M900 K0 L1000 M10 ; Override pressure advance value
M1020 S2 H-1 ; change extruder
G1 F1145.395 ; speed;marker
G1 F998.526 ; speed;marker
G1 X137.249 Y111.145 Z0 E0 ; move
M1020 S0 H-1 ; change extruder
G1 X96.7733 Y-157.013 Z-.1474 E157.012962
G1 X-46.9933 Y-169.365 Z-.1474 E.57202 ; move
G1 X-104.655 Y-66.4955 Z-.1474 E.015427 ; move
G1 F1006.482 ; speed;marker
M2 ; end of program
G90
G21
M1020 S0 H-1 ; change extruder
G22 ; retract
M106 P48 ; enable fan
M106 P2 S25 ; enable additional fan 
M106 P3 S25 ; enable exhaust fan 
M1020 S0 H-1 ; change extruder
M900 K5e-07 L1000 M10 ; Override pressure advance value
G23 ; unretract
G1 F965.824 ; speed;marker
G22 ; retract
G1 X-4.44 Y82.372 E.75805 ; move
M106 P48 ; enable fan
M106 P2 S25 ; enable additional fan 
M106 P3 S25 ; enable exhaust fan 
M106 P48 ; enable fan
M106 P2 S25 ; enable additional fan 
M106 P3 S25 ; enable exhaust fan 
G1 X103.468 Y-41.383 ; move
M900 K0 L1000 M10 ; Override pressure advance value
M104 P200 T0 ; set nozzle temperature
M140 S60 ; set bed temperature
M141 S40;set chamber_temperature
G23 ; unretract
G1 F877.974 ; speed;marker
G22 ; retract
M900 K0 L1000 M10 ; Override pressure advance value
G1 X121.745 Y38.643 ; move
M1020 S1 H-1 ; change extruder
M900 K0 L1000 M10 ; Override pressure advance value
G1 F859.358 ; speed;marker
G1 F930.701 ; speed;marker
G22 ; retract
G1 F1003.198 ; speed;marker
G23 ; unretract
G1 X15.385 Y-181.679 E0 ; move
G1 F982.537 ; speed;marker
M2 ; end of program
G90
G21
M82 ; use absolute distances for extrusion
G92 E0 ; reset extrusion distance
T0 ; change extruder
G92 E0 ; reset extrusion distance
G10 ; retract
G1 X190.391 Y-32.5184 ; move
G1 X153.2027 Y-176.2887 E152.202698
G3 X-169.0462 Y-152.672 I.1 J-.2 E151.658437 ; arc
G2 X10.8251 Y129.133 I.1 J-.2 E151.658437 ; arc
G92 E0 ; reset extrusion distance
T0 ; change extruder
G92 E0 ; reset extrusion distance
M900 K0.01968; Override pressure advance value
G3 X69.7215 Y133.1177 I.1 J-.2 E0 ; arc
M104 S202 ; set nozzle temperature
M140 S62 ; set bed temperature
M141 S42;set chamber_temperature
M900 K5e-07; Override pressure advance value
G1 X-139.138 Y196.0069 E-139.137999
M106 S48 ; enable fan
M106 P2 S12 ; enable additional fan 
M106 P3 S12 ; enable exhaust fan 
G1 X-160.8686 Y-158.5654 ; move
G11 ; unretract
G92 E0 ; reset extrusion distance
M106 S48 ; enable fan
M106 P2 S25 ; enable additional fan 
M106 P3 S25 ; enable exhaust fan 
G1 X-40.669 Y78.348 ; move
T2 ; change extruder
G92 E0 ; reset extrusion distance
G1 X-61.456 Y-183.93 Z-.592
G1 F848.18 ; speed;marker
G1 X57.123 Y-158.927 ; move
T2 ; change extruder
G92 E0 ; reset extrusion distance
G1 X144.391 Y60.161 ; move
G1 X191.601 Y-93.009 Z0
G90
G21
M83 ; use relative distances for extrusion
; MANUAL_TOOL_CHANGE T0 ; change extruder
M104 S202 T2 ; set nozzle temperature
M140 S62 ; set bed temperature
M141 S42;set chamber_temperature
G10 ; retract
M106 S48 ; enable fan
M106 P2 S12 ; enable additional fan 
M106 P3 S12 ; enable exhaust fan 
G11 ; unretract
G1 X.023 Y-.09 Z0 E0
G1 X.008 Y-.181 Z0 E0
G1 X-.042 Y-.258 Z0 E0
G1 X-.12 Y-.309 Z0 E0
G1 X-.211 Y-.323 Z0 E0
G1 X-.301 Y-.3 Z0 E0
G1 X-.373 Y-.242 Z0 E0
G1 X-.415 Y-.16 Z0 E0
G1 X-.421 Y-.067 Z0 E0
G1 X-105.832 Y66.577 Z0 E0 ; arc
; MANUAL_TOOL_CHANGE T0 ; change extruder
G1 X48.364 Y81.774 Z0 E.9037 ; move
G1 X15.952 Y-141.106 Z0 ; move
G1 F1073.181 ; speed;marker
M109 S200 T0 ; set nozzle temperature and wait for it to be reached
M190 S60 ; set bed temperature and wait for it to be reached
M191 S40 ;set chamber_temperature and wait for it to be reached
G1 F840.031 ; speed;marker
G1 F1031.083 ; speed;marker
G10 ; retract
M104 S200 T0 ; set nozzle temperature
M141 S40;set chamber_temperature
M106 S48 ; enable fan
M106 P2 S25 ; enable additional fan 
M106 P3 S25 ; enable exhaust fan 
G1 X48.951 Y-65.001 Z0 E0 ; move
G1 X-128.795 Y-147.925 Z0 ; move
G1 X-98.118 Y-172.146 Z0 ; move
G1 X79.985 Y-27.793 Z0 ; move
G1 X73.222 Y123.939 Z0 E-.93573 ; move
M900 K0; Override pressure advance value
G1 F915.42 ; speed;marker
M900 K5e-07; Override pressure advance value
G90
G21
; MANUAL_TOOL_CHANGE T0 ; change extruder
G92 E0 ; reset extrusion distance
M104 S200 ; set nozzle temperature
M140 S60 ; set bed temperature
M141 S40;set chamber_temperature
G1 E-.697314 F1800 ; retract
G1 X-194.3334 Y39.7527 Z0 ; move
M106 S48 ; enable fan
M106 P2 S12 ; enable additional fan 
M106 P3 S12 ; enable exhaust fan 
G1 X-194.3131 Y39.6912 Z0
G1 X-73.8345 Y25.4766 Z0 ; arc
G1 X80.2725 Y69.8367 Z0 E-70.533992
G1 F954.948 ; speed;marker
G92 E0 ; reset extrusion distance
G1 X-74.0756 Y49.9455 Z0 ; move
M106 S48 ; enable fan
M106 P2 S25 ; enable additional fan 
M106 P3 S25 ; enable exhaust fan 
G1 E70.546992 F1800 ;  ; unretract
; MANUAL_TOOL_CHANGE T2 ; change extruder
G92 E0 ; reset extrusion distance
G1 X107.6538 Y-24.8918 Z0 E.000001 ; move
; MANUAL_TOOL_CHANGE T1 ; change extruder
G92 E0 ; reset extrusion distance
G1 F1045.334 ; speed;marker
M900 K0.1149; Override pressure advance value
M109 S201 ; set nozzle temperature and wait for it to be reached
M190 S61 ; set bed temperature and wait for it to be reached
M106 P2 S255 
M191 S41 ;set chamber_temperature and wait for it to be reached
M106 P2 S0 
; MANUAL_TOOL_CHANGE T1 ; change extruder
G92 E0 ; reset extrusion distance
G1 F1133.301 ; speed;marker
G1 F918.118 ; speed;marker
G1 X107.6032 Y-24.8255 Z0
G1 X107.5319 Y-24.7823 Z0
G1 X107.4496 Y-24.7683 Z0
G1 X107.368 Y-24.7853 Z0
G1 X107.2983 Y-24.8312 Z0
G1 X107.2502 Y-24.8993 Z0
G1 X-133.1841 Y-12.6391 Z0 ; arc
G1 X-195.9108 Y110.7229 Z0 ; move
G1 E-.4 F1800 ; retract
G1 E.013 F1800 ;  ; unretract
M900 K0; Override pressure advance value
G1 E-.387 F1800 ; retract
; MANUAL_TOOL_CHANGE T0 ; change extruder
G92 E0 ; reset extrusion distance
; MANUAL_TOOL_CHANGE T0 ; change extruder
G92 E0 ; reset extrusion distance
G1 X-71.8273 Y195.4512 Z0 ; move
G1 X106.1398 Y34.3111 Z0
G1 X59.7879 Y105.695 Z0 ; move
G90
G21
M1020 S0 H-1 ; change extruder
G1 X58.416 Y-197.138 ; move
G2 X142.475 Y-188.706 I.1 J-.2 E0 ; arc
G1 X53.476 Y-134.987 E53.47649
G1 X24.284 Y120.4 ; move
M109 S202 T2 ; set nozzle temperature and wait for it to be reached
M190 S62 ; set bed temperature and wait for it to be reached
M106 P2 S255 
M191 S42 ;set chamber_temperature and wait for it to be reached
M106 P2 S0 
G10 ; retract
M106 S48 ; enable fan
M106 P2 S25 ; enable additional fan 
M106 P3 S25 ; enable exhaust fan 
G1 X6.629 Y-53.756 E6.62896
M104 S200 T0 ; set nozzle temperature
M140 S60 ; set bed temperature
M141 S40;set chamber_temperature
G11 ; unretract
G10 ; retract
M109 S202 T2 ; set nozzle temperature and wait for it to be reached
M190 S62 ; set bed temperature and wait for it to be reached
M106 P2 S255 
M191 S42 ;set chamber_temperature and wait for it to be reached
M106 P2 S0 
M900 K0.3044 L1000 M10 ; Override pressure advance value
G1 X-28.354 Y-108.368 E.23735 ; move
G11 ; unretract
G1 X127.291 Y-168.006 ; move
G1 F1188.544 ; speed;marker
G1 X60.349 Y33.746 ; move
G1 X188.804 Y162.398 ; move
M106 S48 ; enable fan
M106 P2 S12 ; enable additional fan 
M106 P3 S12 ; enable exhaust fan 
