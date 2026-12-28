G90
G21
M82 ; use absolute distances for extrusion
G92 E0 ; reset extrusion distance
; MANUAL_TOOL_CHANGE T0 ; change extruder
G92 E0 ; reset extrusion distance
G1 Z.504 F7200 ; z
G1 X-46.313 Y-82.966 F7200 ; xyz
G1 Z0 F7200 ; xyz
G1 X-32.845 Y-173.313 F7200 ; xy
M205 X0.848756 Y0.848756 ; adjust jerk
Input shaping is not supported by Marlin < 2.1.2.
Check your firmware version and update your G-code flavor to ´Marlin 2´.
M104 S200 T0 ; set nozzle temperature
M140 S60 ; set bed temperature
M141 S40;set chamber_temperature
G1 X-93.95 Y-10.874
G1 Z.4 F7200 ; normal lift Z
G1 Z0 F7200 ; restore layer Z
G1 X22.768 Y189.881 Z0 F7200 ; xyz
G1 X-17.382 Y-119.277 Z0 F7200 ; xyz
G1 X-169.252 Y97.13 ; move
G1 X70.526 Y44.657 F7200
G1 F1002.986 ; speed;marker
M204 S1500 ; adjust acceleration
M104 S201 T1 ; set nozzle temperature
M140 S61 ; set bed temperature
M141 S41;set chamber_temperature
G10 ; retract
G1 X96.995 Y9.649 Z.001 E95.99492
G1 X-75.014 Y-44.536 E96.47009 ; move
G1 X189.699 Y-185.03 Z0 F7200 ; xyz
G1 X194.626 Y176.378 Z0 F7200 ; xyz
G1 Z.4 F7200 ; normal lift Z
M204 S23606 ; adjust acceleration
M204 S22132 ; adjust acceleration
M109 S202 T2 ; set nozzle temperature and wait for it to be reached
M190 S62 ; set bed temperature and wait for it to be reached
M106 P2 S255 
M191 S42 ;set chamber_temperature and wait for it to be reached
M106 P2 S0 
G1 Z0 F7200 ; restore layer Z
G1 X101.983 Y194.243 Z.94 F7200 ; xyz
G90
G21
M82 ; use absolute distances for extrusion
G92 E0
M1020 S0 H-1
G92 E0
Input shaping is not supported by Marlin < 2.1.2.
Check your firmware version and update your G-code flavor to ´Marlin 2´.
G10 ; retract
G1 Z.4 F7200
G1 X70.7061 Y-8.129 F7200
G1 Z0 F7200
M900 K0.2074 L1000 M10 ; Override pressure advance value
M106 S48
M106 P2 S25
M106 P3 S25
G1 X-128.7898 Y117.1054 E-.961334
G1 X-103.726 Y-109.7278
M204 S39361
G1 F870.533;marker
G1 F838.809;marker
G1 X-162.2677 Y128.145
G1 X-97.3411 Y-93.5583 Z.0476
G1 X-8.2107 Y94.3666 Z-.6811 F7200
G11 ; unretract
G92 E0
M900 K0.336 L1000 M10 ; Override pressure advance value
G1 X192.2485 Y-56.9502 Z0 F7200
G1 F1006.898;marker
M104 S200 T0 ; set nozzle temperature
M140 S60 ; set bed temperature
M141 S40;set chamber_temperature
M204 S1500
G1 X-98.0234 Y-137.3739 F7200
M205 X10 Y10 Z0.2 E2.5
G1 Z.8856 F7200
G1 X.4169 Y131.2817 Z0 F7200
G1 X177.2784 Y-191.0491
M1020 S0 H-1
G92 E0
G1 X142.5069 Y-146.5602 Z-.485 E142.506889
G90
G21
M82 ; use absolute distances for extrusion
G92 E0 ; reset extrusion distance
; MANUAL_TOOL_CHANGE T0 ; change extruder
G92 E0 ; reset extrusion distance
SET_PRESSURE_ADVANCE ADVANCE=5e-07 ; Override pressure advance value
M106 S48 ; enable fan
M106 P2 S25 ; enable additional fan 
M106 P3 S25 ; enable exhaust fan 
SET_VELOCITY_LIMIT SQUARE_CORNER_VELOCITY=10 ; adjust jerk
G1 Z.4 F7200 ; lift Z
G1 X-130.199 Y-81.27 F7200 ; xy
G1 F914.788 ; speed;marker
G1 X42.205 Y97.579 F7200
M106 S48 ; enable fan
M106 P2 S25 ; enable additional fan 
M106 P3 S25 ; enable exhaust fan 
G17 ; XY plane for arc
G3 Z.8 I.132 J0 P1  F7200 ; spiral lift Z
G1 X76.908 Y185.745 F7200 ; xyz
G1 Z0 F7200 ; xyz
G1 F1008.994 ; speed;marker
SET_VELOCITY_LIMIT SQUARE_CORNER_VELOCITY=10 ; adjust jerk
G1 X-154.169 Y105.859 Z0 F7200 ; xyz
SET_VELOCITY_LIMIT ACCEL=5148 ; adjust acceleration
G1 X190.006 Y178.61 ; move
SET_INPUT_SHAPER SHAPER_FREQ_X=0.00 SHAPER_FREQ_Y=0.00 DAMPING_RATIO_X=0.000 DAMPING_RATIO_Y=0.000 ; Override input shaping
G1 X-61.896 Y13.941 F7200
M106 S48 ; enable fan
M106 P2 S25 ; enable additional fan 
M106 P3 S25 ; enable exhaust fan 
M109 S200 ; set nozzle temperature and wait for it to be reached
M190 S60 ; set bed temperature and wait for it to be reached
M191 S40 ;set chamber_temperature and wait for it to be reached
G10 ; retract
SET_VELOCITY_LIMIT ACCEL=1000 ; adjust VELOCITY_LIMIT(accel/jerk)
G92 E0 ; reset extrusion distance
G1 X1.393 Y189.559 F7200
G1 F1104.038 ; speed;marker
G11 ; unretract
G92 E0 ; reset extrusion distance
G1 Z.4 F7200 ; normal lift Z
G1 X125.162 Y-121.01 Z.786 E125.16229
G1 X-52.168 Y4.327 Z0
G1 F1136.349 ; speed;marker
G2 X113.265 Y-31.083 I.1 J-.2 E125.16229 ; arc
G90
G21
M83 ; use relative distances for extrusion
; MANUAL_TOOL_CHANGE T0
M106 S0
M106 P2 S0
M106 P3 S0
SET_VELOCITY_LIMIT ACCEL=1000 ACCEL_TO_DECEL=425.7 MINIMUM_CRUISE_RATIO=0.5743
G1 F1016.545;marker
M106 S48
M106 P2 S25
M106 P3 S25
G1 Z.4 F7200
G1 Z.674 F7200
G1 X58.8444 Y35.8114 F7200
G1 X22.8309 Y154.7374
G1 Z0 F7200
G1 F1037.745;marker
SET_VELOCITY_LIMIT ACCEL=26627 ACCEL_TO_DECEL=11335.1 MINIMUM_CRUISE_RATIO=0.5743
SET_VELOCITY_LIMIT ACCEL=1000 ACCEL_TO_DECEL=425.7 MINIMUM_CRUISE_RATIO=0.5743
SET_VELOCITY_LIMIT ACCEL=14445 ACCEL_TO_DECEL=6149.24 MINIMUM_CRUISE_RATIO=0.5743
G1 X-77.9214 Y3.4061 F7200
G1 X-38.7167 Y193.763 Z.1112 F7200
G1 X137.7409 Y186.2219 Z0 F7200
G1 X-21.5341 Y-190.5697 E.000001
G1 X36.8803 Y-34.5763 F7200
SET_VELOCITY_LIMIT ACCEL=1000 ACCEL_TO_DECEL=425.7 MINIMUM_CRUISE_RATIO=0.5743 SQUARE_CORNER_VELOCITY=9.54458
G1 X6.0786 Y138.0857 E6.078593
SET_VELOCITY_LIMIT ACCEL=4860 ACCEL_TO_DECEL=2068.9 MINIMUM_CRUISE_RATIO=0.5743
SET_VELOCITY_LIMIT ACCEL=1000 ACCEL_TO_DECEL=425.7 MINIMUM_CRUISE_RATIO=0.5743 SQUARE_CORNER_VELOCITY=3.03727
G1 X-94.9899 Y-58.3089 Z0 F7200
SET_VELOCITY_LIMIT SQUARE_CORNER_VELOCITY=10
G1 X-58.6906 Y-72.7793
G90
G21
M82 ; use absolute distances for extrusion
G92 E0
; MANUAL_TOOL_CHANGE T0
G92 E0
G1 X-113.931 Y155.108 F7200
G1 Z.4 F7200
G10 ; retract
G1 X182.141 Y-3.41
G1 Z.8 F7200
G10 S201 ; set nozzle temperature
M116 ; wait for temperature to be reached
M190 S61 ; set bed temperature and wait for it to be reached
M191 S41 ;set chamber_temperature and wait for it to be reached
M572 D0 S5e-07; Override pressure advance value
G1 X125.319 Y-144.721 F7200
G1 Z0 F7200
M204 P1500
G1 Z.4 F7200
G1 X-100.758 Y-135.405 Z0
M204 T18984
G2 X165.063 Y-70.569 I.1 J-.2 E-.46746
G11 ; unretract
G92 E0
G1 X76.024 Y103.777 Z.858 F7200
G1 F1043.685;marker
G1 F1156.884;marker
G1 X147.435 Y-28.297 Z-.136
G1 X54.364 Y88.908 Z0 F7200
M205 X4.41818 Y4.41818
G10 S200 ; set nozzle temperature
M140 S60 ; set bed temperature
M141 S40;set chamber_temperature
M593 F0.00 S0.000
G1 X-168.987 Y160.363 Z-.52 F7200
M204 T1259
G90
G21
M82 ; use absolute distances for extrusion
G92 E0
T0
G92 E0
G10 ; retract
G2 X166.15 Y-148.877 I.1 J-.2 E-1
G1 X-115.302 Y-19.481 E-1
G1 X-163.244 Y132.416 F7200
G1 F1074.603;marker
M204 T39413
G1 X68.36 Y-44.357 F7200
G1 F874.36;marker
G1 Z-.941 F7200
G1 X-138.9 Y191.188 Z0 F7200
G1 X-177.173 Y-31.544 Z-.372 E-178.17288
G1 X-37.837 Y-30.993
G1 F1042.58;marker
G1 X-75.954 Y115.198 Z0 F7200
M593 P"mzv" F188.06
M204 T17790
G11 ; unretract
G92 E0
G10 ; retract
G1 X176.328 Y-77.696 E-1
M204 T29536
G10 S202 ; set nozzle temperature
M116 ; wait for temperature to be reached
M190 S62 ; set bed temperature and wait for it to be reached
M106 P2 S255 
M191 S42 ;set chamber_temperature and wait for it to be reached
M106 P2 S0 
G1 Z.4 F7200
G11 ; unretract
G92 E0
G90
G21
M83 ; use relative distances for extrusion
T0 ; change extruder
G1 X-155.8049 Y-143.1318 F7200 ; xyz
G1 Z0 F7200 ; xyz
G2 X104.2837 Y10.0163 I.1 J-.2 E.445295 ; arc
M207 X17.1326 ; adjust jerk
G1 E-.28 F1800 ; retract
M202 X19645 Y19645 ; adjust acceleration
G1 F1143.837 ; speed;marker
G1 X19.6191 Y117.436 F7200
G1 E.285201 F1800 ;  ; unretract
M104 S201 ; set nozzle temperature
M140 S61 ; set bed temperature
M141 S41;set chamber_temperature
G1 F1110.299 ; speed;marker
G1 Z0 F7200 ; z
M106 S48 ; enable fan
M106 P2 S12 ; enable additional fan 
M106 P3 S12 ; enable exhaust fan 
G1 X-151.9781 Y-136.0315 Z-.6729 E-151.978062
M233 X5e-07 Y5e-07 ; Override pressure advance value
G1 Z-.0735 F7200 ; normal lift Z
G1 X-161.469 Y-184.78 Z-.0735 F7200 ; xyz
M233 X5e-07 Y5e-07 ; Override pressure advance value
M201 X16283 Y16283 ; adjust acceleration
G1 X-68.026 Y-141.791 ; move
G1 Z0 F7200 ; z
G1 X7.501 Y-56.836 E0 ; move
M202 X23065 Y23065 ; adjust acceleration
T2 ; change extruder
G1 X-140.195 Y101.39 ; move
G1 X57.6324 Y-154.9628 Z-.1741 F7200 ; xyz
G1 X199.415 Y161.333 F7200 ; xy
G1 X22.471 Y105.799 Z0
G90
G21
M83 ; use relative distances for extrusion
; MANUAL_TOOL_CHANGE T0 ; change extruder
M900 K0 L1000 M10 ; Override pressure advance value
M900 K0.7951 L1000 M10 ; Override pressure advance value
G10 ; retract
G1 X-88.1295 Y-195.0732 Z0 F7200 ; xyz
Input shaping is only supported by Klipper, RepRapFirmware and Marlin 2.
G1 X-168.0815 Y184.7993 Z0 E.648667 ; move
G1 X127.5606 Y-185.0127 Z0 F7200 ; xy
G1 X127.5839 Y-185.1009 Z0 E0
G1 X127.57 Y-185.191 Z0 E0
G1 X127.5214 Y-185.2681 Z0 E0
G1 X127.446 Y-185.3194 Z0 E0
G1 X127.3564 Y-185.3363 Z0 E0
G1 X127.2675 Y-185.316 Z0 E0
G1 X127.194 Y-185.262 Z0 E0
G1 X127.1483 Y-185.1831 Z0 E0
G1 X127.1379 Y-185.0925 Z0 E0
G1 X127.1644 Y-185.0053 Z0 E0
G1 X-58.8002 Y55.2435 Z0 E0 ; arc
M201 X28998 Y28998 ; adjust acceleration
M109 S200 ; set nozzle temperature and wait for it to be reached
M190 S60 ; set bed temperature and wait for it to be reached
M106 P2 S255 
M191 S40 ;set chamber_temperature and wait for it to be reached
M106 P2 S0 
G1 F1070.066 ; speed;marker
G1 F1012.996 ; speed;marker
G1 X26.153 Y116.466 Z0 E0 ; move
G1 X-.7279 Y-73.297 Z-.1083 F7200 ; xyz
M106 S48 ; enable fan
M106 P2 S12 ; enable additional fan 
M106 P3 S12 ; enable exhaust fan 
G1 X78.1847 Y-116.6895 Z-.5511 F7200 ; xyz
G1 X-98.8827 Y-65.4918 Z0 F7200 ; xyz
G1 X-139.022 Y127.796 Z0 ; move
G1 X-83.433 Y-12.095 Z0 F7200 ; xy
G1 X-83.433 Y-12.0946 Z.5699 F7200 ; z
Input shaping is only supported by Klipper, RepRapFirmware and Marlin 2.
M201 X37417 Y37417 ; adjust acceleration
G1 X138.424 Y126.183 Z.57 F7200 ; xy
G1 X-182.937 Y-114.948 Z.57 ; move
G1 F1016.651 ; speed;marker
G1 X-182.9375 Y-114.948 Z0 F7200 ; z
M900 K0.1242 L1000 M10 ; Override pressure advance value
G90
G21
M83 ; use relative distances for extrusion
; MANUAL_TOOL_CHANGE T0
G1 X-35.336 Y165.923
G1 Z-.368 F7200
G1 X5.383 Y-98.1
G1 X-130.664 Y-11.264 E-.47812
M106 S48
M106 P2 S12
M106 P3 S12
G1 X-80.731 Y173.39 F7200
G1 Z0 F7200
; MANUAL_TOOL_CHANGE T2
M104 S202 ; set nozzle temperature
M140 S62 ; set bed temperature
M141 S42;set chamber_temperature
M593 F0.00 D0.000
M593 F170.89 D0.000
G1 X99.175 Y-5.902
G2 X133.416 Y6.526 I.1 J-.2 E0
G1 Z.4 F7200
M205 X0.188668 Y0.188668
G10 ; retract
G1 X127.745 Y-174.426
G1 X-124.729 Y-110.533 F7200
G1 Z0 F7200
G1 X-44.366 Y50.137 F7200
M900 K0; Override pressure advance value
G1 X-149.032 Y17.187
G2 X-151.424 Y-163.328 I.1 J-.2 E0
; MANUAL_TOOL_CHANGE T1
G1 X-47.118 Y196.472 F7200
G1 X194.174 Y-189.852
G90
G21
M82 ; use absolute distances for extrusion
G92 E0
; MANUAL_TOOL_CHANGE T0
G92 E0
G1 X-187.627 Y-111.803
G92 E0
G92 E0
G1 E-.7 F1800
M204 P329
M204 P1500
M900 K0 L1000 M10 ; Override pressure advance value
G92 E0
G1 X117.945 Y11.573 F7200
G1 Z0 F7200
G1 X9.559 Y153.96 Z.547 F7200
G1 X-25.779 Y-149.845 Z0 F7200
G1 X105.85 Y-118.875
M205 X10 Y10 Z0.2 E2.5
M205 J0.000
M900 K0 L1000 M10 ; Override pressure advance value
G1 X-136.487 Y22.045 E-136.48683
G1 F907.386;marker
M204 T10848
G2 X-31.404 Y-177.778 I.1 J-.2 E-135.55913
G1 X38.961 Y160.228
M106 S48
M106 P2 S12
M106 P3 S12
G1 X-16.779 Y-30.07 F7200
G1 X22.826 Y-173.082 F7200
G1 X-126.184 Y81.939 Z0 F7200
G1 X-162.004 Y88.223
G1 X-20.017 Y49.811 E-135.55913
G1 X102.019 Y171.575 F7200
G90
G21
M82 ; use absolute distances for extrusion
G92 E0
; MANUAL_TOOL_CHANGE T0
G92 E0
G1 Z.4 F7200
G1 Z-.166 F7200
G1 X70.939 Y188.264 F7200
G1 Z0 F7200
G2 X-168.149 Y5.043 I.1 J-.2 E0
M205 X10.497 Y10.497
G1 E-.7 F1800
M109 S200 ; set nozzle temperature and wait for it to be reached
M190 S60 ; set bed temperature and wait for it to be reached
M106 P2 S255 
M191 S40 ;set chamber_temperature and wait for it to be reached
M106 P2 S0 
G1 Z.4 F7200
M204 S13361
G1 F868.617;marker
G1 Z0 F7200
G1 Z.4 F7200
G1 Z-.222 F7200
G1 F897.652;marker
G1 X-3.833 Y40.095 E-.7
M205 X2.15921 Y2.15921
G1 X-51.464 Y-136.881 Z0 F7200
G1 Z0 F7200
M104 S202 ; set nozzle temperature
M140 S62 ; set bed temperature
M141 S42;set chamber_temperature
G1 E.013 F1800
G1 X-33.98 Y44.412
Input shaping is only supported by Klipper, RepRapFirmware and Marlin 2.
G90
G21
M82 ; use absolute distances for extrusion
G92 E0 ; reset extrusion distance
; MANUAL_TOOL_CHANGE T0 ; change extruder
G92 E0 ; reset extrusion distance
G1 Z0 F7200 ; z
; MANUAL_TOOL_CHANGE T2 ; change extruder
G92 E0 ; reset extrusion distance
G3 X-163.6401 Y31.9585 I.1 J-.2 E.000001 ; arc
G1 F1165.893 ; speed;marker
G1 F846.196 ; speed;marker
G1 X-194.1229 Y16.0394 F7200 ; xyz
G1 Z-.9365 F7200 ; xyz
M104 S200 T0 ; set nozzle temperature
M140 S60 ; set bed temperature
M141 S40;set chamber_temperature
G1 F1161.269 ; speed;marker
M106 S48 ; enable fan
M106 P2 S12 ; enable additional fan 
M106 P3 S12 ; enable exhaust fan 
G1 F886.143 ; speed;marker
G1 F890.357 ; speed;marker
G1 X-49.5318 Y50.2817 Z0 F7200 ; xyz
M104 S201 T1 ; set nozzle temperature
M140 S61 ; set bed temperature
M141 S41;set chamber_temperature
M204 S24372 ; adjust acceleration
M205 X5.38555 Y5.38555 Z0 E0 ; adjust jerk
; MANUAL_TOOL_CHANGE T0 ; change extruder
G92 E0 ; reset extrusion distance
G1 X-198.5343 Y-192.5504 Z0 F7200 ; xyz
M106 S48 ; enable fan
M106 P2 S12 ; enable additional fan 
M106 P3 S12 ; enable exhaust fan 
G1 Z.4 F7200 ; lift Z
G3 X31.857 Y-130.397 I.1 J-.2 E-.05238 ; arc
; MANUAL_TOOL_CHANGE T1 ; change extruder
G92 E0 ; reset extrusion distance
; MANUAL_TOOL_CHANGE T0 ; change extruder
G92 E0 ; reset extrusion distance
G1 X-82.075 Y-46.691 ; move
G1 E-.83528 F1800 ; retract
G1 Z0 F7200 ; restore layer Z
G90
G21
M82 ; use absolute distances for extrusion
G92 E0 ; reset extrusion distance
; MANUAL_TOOL_CHANGE T0 ; change extruder
G92 E0 ; reset extrusion distance
M900 K5e-07 L1000 M10 ; Override pressure advance value
Input shaping is only supported by Klipper, RepRapFirmware and Marlin 2.
G1 X-144.028 Y-131.176 F7200 ; xyz
G1 Z0 F7200 ; xyz
; MANUAL_TOOL_CHANGE T1 ; change extruder
G92 E0 ; reset extrusion distance
G1 Z.4 F7200 ; lift Z
G1 Z.8 F7200 ; normal lift Z
G1 F1019.057 ; speed;marker
G1 Z1.2 F7200 ; normal lift Z
G1 F983.855 ; speed;marker
Input shaping is only supported by Klipper, RepRapFirmware and Marlin 2.
G1 X-49.102 Y-.225 Z0 E-49.10178
G1 X50.946 Y-7.336 ; move
; MANUAL_TOOL_CHANGE T2 ; change extruder
G92 E0 ; reset extrusion distance
G1 X-31.419 Y195.3 Z-.949
G1 F945.765 ; speed;marker
; MANUAL_TOOL_CHANGE T2 ; change extruder
G92 E0 ; reset extrusion distance
G1 X-31.879 Y-52.947 E0 ; move
M106 S48 ; enable fan
M106 P2 S25 ; enable additional fan 
M106 P3 S25 ; enable exhaust fan 
G1 F1198.015 ; speed;marker
G1 X23.907 Y-189.754 Z0 F7200 ; xyz
G1 X-23.902 Y-9.019 F7200 ; xy
G1 X-35.34 Y-69.36 Z.462 F7200 ; xyz
G1 F1190.668 ; speed;marker
M204 S9065 ; adjust acceleration
G1 X164.486 Y-90.631 E.51363 ; move
M204 S16421 ; adjust acceleration
; MANUAL_TOOL_CHANGE T1 ; change extruder
G92 E0 ; reset extrusion distance
G1 X-167.699 Y102.506 F7200 ; xy
G90
G21
M83 ; use relative distances for extrusion
; MANUAL_TOOL_CHANGE T0 ; change extruder
G3 X-191.9406 Y-36.8853 I.1 J-.2 E.084092 ; arc
; MANUAL_TOOL_CHANGE T2 ; change extruder
M204 S39109 ; adjust acceleration
G1 Z0 F7200 ; z
G1 Z-.7327 F7200 ; z
G1 X-61.1944 Y134.2155 F7200 ; xyz
G1 Z-.0723 F7200 ; xyz
G1 X87.0223 Y-135.6896 Z0 F7200 ; xyz
M900 K0; Override pressure advance value
M204 S2317 ; adjust acceleration
M205 X16.8829 Y16.8829 ; adjust jerk
M900 K0; Override pressure advance value
G1 F1175.13 ; speed;marker
M900 K0.9008; Override pressure advance value
G3 X-189.4028 Y48.6434 I.1 J-.2 E.000001 ; arc
M104 S200 T0 ; set nozzle temperature
M116 ; wait for temperature to be reached
M190 S60 ; set bed temperature and wait for it to be reached
M106 P2 S255 
M191 S40 ;set chamber_temperature and wait for it to be reached
M106 P2 S0 
G1 X137.7144 Y119.8111 Z0 F7200 ; xyz
M204 S24157 ; adjust acceleration
G1 F899.506 ; speed;marker
G1 Z.4 F7200 ; lift Z
G1 Z0 F7200 ; restore layer Z
G1 X127.0143 Y185.6836 F7200 ; xy
M204 S13439 ; adjust acceleration
G17 ; XY plane for arc
G3 Z.4 I.132 J0 P1  F7200 ; spiral lift Z
Input shaping is only supported by Klipper, RepRapFirmware and Marlin 2.
G1 X-3.663 Y106.9551 Z.685 F7200 ; xyz
G1 X-128.7455 Y-47.9652 Z0 F7200 ; xyz
G1 X71.974 Y177.9931 ; move
G1 X-135.891 Y-54.6992 E.845173 ; move
M1020 S0 H-1
G1 X113.164 Y-30.637 F7200
G1 E-.8908 F1800
M103 ; extruder off
G1 Z.4 F7200
G1 X122.735 Y-35.845 F7200
G1 Z0 F7200
G1 F820.804;marker
G1 X31.254 Y75.698
M126
M106 P2 S25
M106 P3 S25
M101 ; extruder on
G1 E.013 F1800
M73 P100
M204 S24313
G1 F1099.412;marker
M204 S31086
M127
M106 P2 S0
M106 P3 S0
G1 X43.734 Y-61.9 F7200
M204 S21610
G1 F932.997;marker
Input shaping is only supported by Klipper, RepRapFirmware and Marlin 2.
G1 X-181.729 Y-199.204 Z-.814 F7200
G3 X37.081 Y-188.738 I.1 J-.2 E.013
M1020 S1 H-1
G1 X-120.299 Y164.24 Z0 F7200
M205 X17.7764 Y17.7764 Z0.2 E2.5
G1 X79.908 Y-102.725 F7200
M204 S11440
M900 K0.4987 L1000 M10 ; Override pressure advance value
M204 S19882
G1 X77.603 Y26.262 F7200
G1 X-194.967 Y-45.174
G1 X144.488 Y54.061 E.26522
M135 T0 ; change extruder
G1 X-112.1958 Y-109.8809 F7200 ; xyz
G1 Z0 F7200 ; xyz
Input shaping is only supported by Klipper, RepRapFirmware and Marlin 2.
G1 Z.4 F7200 ; normal lift Z
G1 X137.6117 Y54.0505 ; move
G1 X199.757 Y64.044 F7200
M205 X0.781319 Y0.781319 ; adjust jerk
G1 E-.28 F1800 ; retract
M103 ; extruder off
M204 S33391 ; adjust acceleration
G1 Z0 F7200 ; restore layer Z
G1 F1013.211 ; speed;marker
M900 K0; Override pressure advance value
M204 S24333 ; adjust acceleration
G1 E-.42 F1800 ; retract
M103 ; extruder off
G1 Z.2241 F7200 ; z
G1 X-70.029 Y-76.914 ; move
G1 X-116.1501 Y-20.8621 Z0 F7200 ; xyz
G1 X-100.4435 Y-127.2404 Z.543 F7200 ; xyz
G1 X-79.1727 Y-5.4368 Z-.1036 F7200 ; xyz
M205 X13.7389 Y13.7389 ; adjust jerk
M73 P99 ; update progress
M101 ; extruder on
G1 E.713 F1800 ;  ; unretract
G1 X-56.133 Y-167.6765 Z0 F7200 ; xyz
M204 S16171 ; adjust acceleration
G1 X152.2162 Y-34.5852 ; move
M135 T2 ; change extruder
G1 X-32.4397 Y94.6969 Z.7513 F7200 ; xyz
M190 S62 ; set bed temperature and wait for it to be reached
M106 P2 S255 
M191 S42 ;set chamber_temperature and wait for it to be reached
M106 P2 S0 
G90
G21
; MANUAL_TOOL_CHANGE T0 ; change extruder
G1 X-14.877 Y111.092 Z0
G1 X43.65 Y50.676 Z0 ; move
G1 X35.304 Y-106.413 Z0 ; move
G1 X-166.244 Y102.738 Z0 F7200
G1 X-179.881 Y128.909 Z0 ; move
G1 X-10.842 Y-184.324 Z0 E184.32359
G1 X-10.842 Y-184.324 Z.4 F7200 ; normal lift Z
G1 X-23.207 Y-14.103 Z0
G1 X-23.207 Y-14.103 Z0 F7200 ; z
G1 X-23.184 Y-14.194 Z0
G1 X-23.199 Y-14.286 Z0
G1 X-23.251 Y-14.363 Z0
G1 X-23.33 Y-14.413 Z0
G1 X-23.422 Y-14.426 Z0
G1 X-23.512 Y-14.401 Z0
G1 X-23.583 Y-14.341 Z0
G1 X-23.624 Y-14.257 Z0
G1 X-23.627 Y-14.164 Z0
G1 X-23.592 Y-14.077 Z0
G1 X-23.524 Y-14.013 Z0
G1 X-23.436 Y-13.982 Z0
G1 X-23.343 Y-13.989 Z0
G1 X151.149 Y189.585 Z0 ; arc
M204 S6709 ; adjust acceleration
G1 X151.097 Y189.652 Z0 E.01254
G1 X151.025 Y189.695 Z0 E.01254
G1 X150.942 Y189.708 Z0 E.01254
G1 X150.86 Y189.69 Z0 E.01254
G1 X150.791 Y189.643 Z0 E.01254
G1 X150.743 Y189.574 Z0 E.01254
G1 X150.725 Y189.491 Z0 E.01254
G1 X150.738 Y189.408 Z0 E.01254
G1 X-186.513 Y-110.953 Z0 E.01254 ; arc
G1 X-186.513 Y-110.953 Z.4 F7200 ; normal lift Z
G1 X-160.055 Y169.584 Z.4 ; move
G1 X12.759 Y-22.199 Z.4 F7200 ; xyz
G1 X12.759 Y-22.199 Z-.945 F7200 ; xyz
G1 X-184.595 Y188.597 Z0 E-188.59737
G1 X-129.793 Y62.679 Z-.378 F7200 ; xyz
; MANUAL_TOOL_CHANGE T1 ; change extruder
G1 X-58.93 Y-193.074 Z-.54 F7200 ; xyz
G1 X-152.453 Y-92.747 Z0 F7200 ; xyz
G1 X-146.258 Y40.588 Z0 ; move
G90
G21
M108 T0
G1 X68.186 Y185.583 F7200
G1 Z0 F7200
G1 X34.083 Y97.157 F7200
M900 K0.6373; Override pressure advance value
G1 X134.89 Y-175.394 F7200
G1 X196.025 Y-144.563
G1 X-186.923 Y-43.464 F7200
G1 E-.7 F1800
Input shaping is only supported by Klipper, RepRapFirmware and Marlin 2.
M204 S6445
M108 T0
G1 X144.995 Y-127.169
G1 X133.177 Y68.884 Z-.216
G1 X-142.577 Y41.407 E0
G1 X136.302 Y65.722 Z0 F7200
G1 F963.679;marker
G1 X-9.831 Y72.888 F7200
G1 Z.4 F7200
G1 X99.519 Y-160.255 Z.4 F7200
G1 F1019.161;marker
G1 X-131.743 Y191.562 F7200
G1 X-25.221 Y35.83 Z0 E-25.22114
G2 X-18.604 Y-23.249 I.1 J-.2 E0
G1 X-128.853 Y-70.77 Z-.814 E-128.85349
G90
G21
; MANUAL_TOOL_CHANGE T0 ; change extruder
M106 P48 ; enable fan
M106 P2 S12 ; enable additional fan 
M106 P3 S12 ; enable exhaust fan 
G1 F1150.363 ; speed;marker
M106 S0 ; disable fan
M106 P2 S0 ; disable additional fan 
M106 P3 S0 ; disable exhaust fan 
M104 P202 ; set nozzle temperature
M140 S62 ; set bed temperature
M141 S42;set chamber_temperature
M204 S33532 ; adjust acceleration
M104 P202 ; set nozzle temperature
M141 S42;set chamber_temperature
G1 X-51.511 Y-38.009 E0 ; move
G1 X-56.6614 Y66.9437 F7200 ; xyz
G1 Z.0545 F7200 ; xyz
M109 P200 ; set nozzle temperature and wait for it to be reached
M190 S60 ; set bed temperature and wait for it to be reached
M191 S40 ;set chamber_temperature and wait for it to be reached
G1 X36.91 Y122.773 E0 ; move
G1 X-77.583 Y-180.054 Z0
G1 X-81.621 Y-182.057 ; move
G1 X87.694 Y33.55 ; move
G1 X-50.563 Y-131.067 E.95591 ; move
G1 Z.4 F7200 ; normal lift Z
G1 F892.249 ; speed;marker
G1 X41.187 Y-199.463 E.95591 ; move
Input shaping is only supported by Klipper, RepRapFirmware and Marlin 2.
G1 X21.695 Y144.289 F7200 ; xy
; MANUAL_TOOL_CHANGE T1 ; change extruder
M204 S22744 ; adjust acceleration
G1 Z0 F7200 ; restore layer Z
G10 ; retract
G1 X1.842 Y166.909 F7200 ; xy
G17 ; XY plane for arc
G3 Z.4 I.132 J0 P1  F7200 ; spiral lift Z
Input shaping is only supported by Klipper, RepRapFirmware and Marlin 2.
G1 Z.8 F7200 ; normal lift Z
G90
G21
M1020 S0 H-1
G1 X-1.142 Y-183.182
G1 X49.74 Y-21.551
G1 X189.135 Y-146.282
G1 F801.459;marker
G1 X30.668 Y65.826 F7200
G1 Z0 F7200
M1020 S1 H-1
G1 F1159.69;marker
Input shaping is only supported by Klipper, RepRapFirmware and Marlin 2.
G10 ; retract
G1 Z.4 F7200
G1 Z0 F7200
M900 K5e-07 L1000 M10 ; Override pressure advance value
G1 X53.838 Y-198.243
G1 X20.981 Y11.287 E0
M106 S0
M106 P2 S0
M106 P3 S0
G1 Z-.615 F7200
G1 Z0 F7200
G1 X-42.359 Y141.97 E-.89719
G1 Z0 F7200
M900 K0 L1000 M10 ; Override pressure advance value
G1 F987.151;marker
G90
G21
; MANUAL_TOOL_CHANGE T0 ; change extruder
G92 E0 ; reset extrusion distance
M104 P201 ; set nozzle temperature
M140 S61 ; set bed temperature
M141 S41;set chamber_temperature
M106 S0 ; disable fan
M106 P2 S0 ; disable additional fan 
M106 P3 S0 ; disable exhaust fan 
M204 S16108 ; adjust acceleration
G1 X-150.0158 Y129.0605 Z0 E.182284 ; move
G1 X-153.5592 Y-192.8329 Z0 F7200
M109 P202 ; set nozzle temperature and wait for it to be reached
M190 S62 ; set bed temperature and wait for it to be reached
M106 P2 S255 
M191 S42 ;set chamber_temperature and wait for it to be reached
M106 P2 S0 
; MANUAL_TOOL_CHANGE T1 ; change extruder
G92 E0 ; reset extrusion distance
G1 X11.8033 Y170.5941 Z-.568 F7200 ; xyz
; MANUAL_TOOL_CHANGE T0 ; change extruder
G92 E0 ; reset extrusion distance
G1 X169.2237 Y-198.2162 Z-.568 F7200 ; xy
Input shaping is only supported by Klipper, RepRapFirmware and Marlin 2.
; MANUAL_TOOL_CHANGE T1 ; change extruder
G92 E0 ; reset extrusion distance
G1 F944.466 ; speed;marker
M109 P201 ; set nozzle temperature and wait for it to be reached
M190 S61 ; set bed temperature and wait for it to be reached
M106 P2 S255 
M191 S41 ;set chamber_temperature and wait for it to be reached
M106 P2 S0 
G1 X5.5078 Y110.1451 Z.6856 F7200 ; xyz
G1 F1152.147 ; speed;marker
Input shaping is only supported by Klipper, RepRapFirmware and Marlin 2.
G1 X35.616 Y-187.177 Z.686 ; move
G1 X85.644 Y109.389 Z0
G1 F801.457 ; speed;marker
M204 S36415 ; adjust acceleration
; MANUAL_TOOL_CHANGE T0 ; change extruder
G92 E0 ; reset extrusion distance
M2 ; end of program
G90
G21
; MANUAL_TOOL_CHANGE T0 ; change extruder
Input shaping is only supported by Klipper, RepRapFirmware and Marlin 2.
; MANUAL_TOOL_CHANGE T0 ; change extruder
M204 S4341 ; adjust acceleration
G1 Z-.1371 F7200 ; z
G1 X-82.4729 Y115.914 E.000001 ; move
M900 K5e-07 L1000 M10 ; Override pressure advance value
Input shaping is only supported by Klipper, RepRapFirmware and Marlin 2.
Input shaping is only supported by Klipper, RepRapFirmware and Marlin 2.
G1 X195.8668 Y-29.2936 Z0 E195.866772
M900 K5e-07 L1000 M10 ; Override pressure advance value
M104 P202 ; set nozzle temperature
M140 S62 ; set bed temperature
M141 S42;set chamber_temperature
G1 F949.154 ; speed;marker
M104 P202 ; set nozzle temperature
M141 S42;set chamber_temperature
Input shaping is only supported by Klipper, RepRapFirmware and Marlin 2.
G2 X95.9617 Y115.8894 I.1 J-.2 E0 ; arc
G22 ; retract
G1 F1140.804 ; speed;marker
G1 F849.905 ; speed;marker
G1 X94.0531 Y-78.9099 ; move
M205 X19.5961 Y19.5961 Z0.2 E2.5 ; adjust jerk
M104 P200 ; set nozzle temperature
M140 S60 ; set bed temperature
M141 S40;set chamber_temperature
G1 X41.982 Y-4.084 F7200
; MANUAL_TOOL_CHANGE T0 ; change extruder
G1 X-14.808 Y47.757 ; move
G1 X-80.77 Y-54.1274 Z0 F7200 ; xyz
Input shaping is only supported by Klipper, RepRapFirmware and Marlin 2.
M900 K5e-07 L1000 M10 ; Override pressure advance value
G1 X181.799 Y-5.373 F7200
G1 X27.882 Y-36.801 Z-.201 E27.88197
M2 ; end of program
G90
G21
M82 ; use absolute distances for extrusion
G92 E0 ; reset extrusion distance
T0 ; change extruder
G92 E0 ; reset extrusion distance
G1 X-126.5382 Y-5.6775 Z0
G92 E0 ; reset extrusion distance
M109 S200 T0 ; set nozzle temperature and wait for it to be reached
M190 S60 ; set bed temperature and wait for it to be reached
M106 P2 S255 
M191 S40 ;set chamber_temperature and wait for it to be reached
M106 P2 S0 
G1 X-73.5321 Y70.904 Z0 F7200 ; xy
G1 X-151.9615 Y50.6817 Z0 E-50.681668
G1 F854.039 ; speed;marker
T2 ; change extruder
G92 E0 ; reset extrusion distance
G1 X-129.4523 Y-113.2957 Z.1862 F7200 ; xyz
M204 S28970 ; adjust acceleration
G1 X-129.4523 Y-113.2957 Z.5862 F7200 ; normal lift Z
G1 X-129.4523 Y-113.2957 Z.9862 F7200 ; normal lift Z
M204 S539 ; adjust acceleration
G1 X-129.429 Y-113.381 Z.986 E.03956
G1 X-129.441 Y-113.469 Z.986 E.07913
G1 X-129.486 Y-113.545 Z.986 E.11869
G1 X-129.557 Y-113.598 Z.986 E.15825
G1 X-129.644 Y-113.619 Z.986 E.19781
G1 X-129.731 Y-113.605 Z.986 E.23738
G1 X-129.806 Y-113.558 Z.986 E.27694
G1 X-129.857 Y-113.485 Z.986 E.3165
G1 X-129.876 Y-113.399 Z.986 E.35606
G1 X-129.859 Y-113.312 Z.986 E.39563
G1 X-129.81 Y-113.238 Z.986 E.43519
G1 X-129.737 Y-113.189 Z.986 E.47475
G1 X-128.328 Y-5.259 Z.986 E.51431 ; arc
G1 F804.905 ; speed;marker
G1 X96.7733 Y-157.013 Z-.1474 E157.527275
G1 X96.7964 Y-157.0979 Z-.1474 E157.501505
G1 X96.785 Y-157.1852 Z-.1474 E157.475736
G1 X96.7407 Y-157.2612 Z-.1474 E157.449966
G1 X96.6705 Y-157.3143 Z-.1474 E157.424196
G1 X96.5853 Y-157.3362 Z-.1474 E157.398427
G1 X96.4982 Y-157.3236 Z-.1474 E157.372657
G1 X96.4227 Y-157.2783 Z-.1474 E157.346888
G1 X96.3706 Y-157.2073 Z-.1474 E157.321118
G1 X96.3499 Y-157.1218 Z-.1474 E157.295349
G1 X96.3638 Y-157.0349 Z-.1474 E157.269579
G1 X96.4101 Y-156.9601 Z-.1474 E157.243809
G1 X96.4818 Y-156.909 Z-.1474 E157.21804
G1 X96.5676 Y-156.8894 Z-.1474 E157.19227
G1 X172.5453 Y38.406 Z-.1474 E157.166501 ; arc
G1 X-130.2098 Y70.8213 Z.7505 E86.34524
G1 X-130.2098 Y70.8213 Z1.1505 F7200 ; lift Z
G1 X-90.3134 Y-148.8904 Z1.1505 F7200 ; xyz
G1 X-90.3134 Y-148.8904 Z0 F7200 ; xyz
G1 X-143.3879 Y97.236 Z0 F7200
M106 S0 ; disable fan
M106 P2 S0 ; disable additional fan 
M106 P3 S0 ; disable exhaust fan 
T2 ; change extruder
G92 E0 ; reset extrusion distance
G1 E70.895897 F1800 ;  ; unretract
G90
G21
M82 ; use absolute distances for extrusion
G92 E0
; MANUAL_TOOL_CHANGE T0
G92 E0
M205 X0.844842 Y0.844842
M106 S48
M106 P2 S25
M106 P3 S25
M204 S32834
; MANUAL_TOOL_CHANGE T1
G92 E0
G92 E0
M204 S38832
M104 S200 ; set nozzle temperature
M140 S60 ; set bed temperature
M141 S40;set chamber_temperature
G1 F810.355;marker
G1 X.023 Y-.083 Z0 E-.08574
G1 X.013 Y-.169 Z0 E-.17148
G1 X-.029 Y-.244 Z0 E-.25721
G1 X-.096 Y-.298 Z0 E-.34295
G1 X-.179 Y-.323 Z0 E-.42869
G1 X-.265 Y-.314 Z0 E-.51443
G1 X-.341 Y-.274 Z0 E-.60016
G1 X-.396 Y-.208 Z0 E-.6859
G1 X-.422 Y-.126 Z0 E-.77164
G1 X-.415 Y-.04 Z0 E-.85738
G1 X-104.436 Y80.979 Z0 E-.94311
; MANUAL_TOOL_CHANGE T0
G92 E0
G1 X64.96 Y-141.092 Z0
G1 F1117.78;marker
G1 X48.914 Y12.428 Z.086 F7200
M900 K0; Override pressure advance value
G1 F859.358;marker
G1 F930.701;marker
G1 X-176.668 Y42.667 Z.086 E-.92628
G1 X81.902 Y59.901 Z.173
G1 X81.902 Y59.901 Z.573 F7200
G1 F1045.535;marker
G1 X81.902 Y59.901 Z0 F7200
M204 S24067
G1 X186.32 Y-91.687 Z0
G1 E1.63094 F1800
G90
G21
M1020 S0 H-1
M106 S48
M106 P2 S12
M106 P3 S12
G1 X-100.691 Y-123.2 F7200
G1 X-82.945 Y-35.675 Z.028 F7200
G10 ; retract
G1 X-68.394 Y107.48 Z0 F7200
G1 Z.4 F7200
G1 Z0 F7200
G1 Z0 F7200
G1 X-30.369 Y150.437 F7200
G1 Z.4 F7200
G1 X-40.669 Y78.348
M1020 S2 H-1
M204 S13854
G1 X57.123 Y-158.927
M1020 S2 H-1
M204 S34439
G1 X192.151 Y155.873 F7200
M204 S2412
M1020 S2 H-1
M106 S0
M106 P2 S0
M106 P3 S0
G90
G21
M1020 S0 H-1
G92 E0
G1 X58.3715 Y-50.3615
G1 X160.2786 Y-179.6325
G1 X157.4019 Y148.8413
M1020 S0 H-1
G92 E0
G1 X-81.7741 Y48.3637 E.903703
G1 X-117.6758 Y17.763 E.903703
M106 S48
M106 P2 S12
M106 P3 S12
G1 X-18.9022 Y-32.1638 F7200
G1 Z0 F7200
M204 S24177
G1 Z-.1197 F7200
G1 X90.697 Y27.9976 Z0
Input shaping is only supported by Klipper, RepRapFirmware and Marlin 2.
M204 S17743
M1020 S2 H-1
G92 E0
G1 X8.9221 Y82.7281 Z.325 F7200
G1 X-44.7456 Y-150.03 Z0 F7200
G1 X-133.705 Y147.925 E-.64397
G1 X181.637 Y-79.741 F7200
G1 X-100.08 Y-144.568
G1 X88.666 Y27.793 E-.24405
G11 ; unretract
G92 E0
G1 X65.222 Y199.856
M106 S48
M106 P2 S25
M106 P3 S25
G17
G3 Z.4 I.132 J0 P1  F7200
G1 F915.42;marker
Input shaping is only supported by Klipper, RepRapFirmware and Marlin 2.
M205 X3.30756 Y3.30756 Z0 E0
G10 ; retract
