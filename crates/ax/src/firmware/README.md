# Uno R3 and BME280 startup test

Use an [Arduino Uno R3](https://docs.arduino.cc/hardware/uno-rev3/) with a 16 MHz ATmega328P, 5 V logic and the standard Uno bootloader. The sensor must be the [Adafruit BME280 breakout](https://learn.adafruit.com/adafruit-bme280-humidity-barometric-pressure-temperature-sensor-breakout/pinouts) with a regulator and level shifting. A bare BME280 cannot take 5 V.

Disconnect power before wiring.

| Uno R3 | Adafruit breakout |
| --- | --- |
| 5V | VIN |
| GND | GND |
| A4 (SDA, digital 18) | SDI / SDA |
| A5 (SCL, digital 19) | SCK / SCL |

Leave CS and SDO unconnected and the ADDR jumper open for I²C address `0x77`. Use a single sensor. The 100 kHz bus needs pull-ups on both lines outside the MCU. Check the breakout and bus for those pull-ups. Leave D13 free for the built-in LED marked **L**. Kelvin checks the schematic and the routes to the two modules. Verify the physical connections and the jumper on your breakout before plugging in the board.

## Read the result

Ignore bootloader flashes. The program resets the sensor after checking its identity, then requests one forced measurement of humidity, pressure and temperature at 1× oversampling.

- **Steady L** means the sensor returned ID `0x60`, the measuring bit rose and cleared, and the humidity and measurement registers read back as `0x01` and `0x24` after the sensor returned to sleep.
- **Flashing L** means a bus transaction failed, a wait timed out or a register check failed. Check wiring, power and address before resetting the Uno.
- **Dark L** gives no verdict.

The test runs once per reset. It checks conversion completion only. It does not validate readings, calibration or the rest of the board.

See the [Bosch BME280 datasheet, sections 3.3 and 5.4](https://www.bosch-sensortec.com/media/boschsensortec/downloads/datasheets/bst-bme280-ds002.pdf).
