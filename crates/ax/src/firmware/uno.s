.text
.equ LED, 5
.equ SDA, 4
.equ SCL, 5
.equ TWBR, 184
.equ TWSR, 185
.equ TWDR, 187
.equ TWCR, 188

reset:
    cli
    ldi r16, 8
    out 62, r16
    ldi r16, 255
    out 61, r16
    cbi 5, LED
    sbi 4, LED
    cbi 7, SDA
    cbi 7, SCL
    rcall delay
    ldi r16, 0
    sts TWSR, r16
    ldi r16, 72
    sts TWBR, r16

identify_bme280:
    ldi r21, 0xd0
    rcall read_register
    cpi r20, 0x60
    brne failure

reset_sensor:
    rcall begin_write
    ldi r16, 0xe0
    rcall send_byte
    ldi r16, 0xb6
    rcall send_byte
    rcall stop
    rcall delay

enable_humidity:
    rcall begin_write
    ldi r16, 0xf2
    rcall send_byte
    ldi r16, 1
    rcall send_byte
    rcall stop

force_conversion:
    rcall begin_write
    ldi r16, 0xf4
    rcall send_byte
    ldi r16, 0x25
    rcall send_byte
    rcall stop
    ldi r21, 0xf3
    ldi r22, 64
wait_busy:
    rcall read_register
    sbrc r20, 3
    rjmp busy
    dec r22
    brne wait_busy
    rjmp failure
busy:
    ldi r22, 64
wait_ready:
    rcall read_register
    sbrs r20, 3
    rjmp verify_configuration
    dec r22
    brne wait_ready
    rjmp failure

verify_configuration:
    ldi r21, 0xf2
    rcall read_register
    cpi r20, 1
    brne failure
    ldi r21, 0xf4
    rcall read_register
    cpi r20, 0x24
    brne failure
    sbi 5, LED
pass:
    rjmp pass

failure:
    ldi r16, 0
    sts TWCR, r16
blink:
    sbi 3, LED
    rcall delay
    rjmp blink

read_register:
    rcall begin_write
    mov r16, r21
    rcall send_byte
    ldi r17, 0x10
    rcall start
    ldi r16, 0xef
    ldi r17, 0x40
    rcall transmit
    ldi r17, 0x58
    ldi r16, 0x84
    rcall exchange
    lds r20, TWDR
    rcall stop
    ret

begin_write:
    ldi r17, 0x08
    rcall start
    ldi r16, 0xee
    ldi r17, 0x18
    rjmp transmit
start:
    ldi r16, 0xa4
    rjmp exchange
send_byte:
    ldi r17, 0x28
transmit:
    sts TWDR, r16
    ldi r16, 0x84
exchange:
    sts TWCR, r16
    ldi r24, 0
    ldi r25, 0
wait_interrupt:
    lds r16, TWCR
    sbrc r16, 7
    rjmp check_status
    sbiw r24, 1
    brne wait_interrupt
    rjmp failure
check_status:
    lds r16, TWSR
    andi r16, 0xf8
    cp r16, r17
    brne failure
    ret
stop:
    ldi r16, 0x94
    sts TWCR, r16
    ldi r24, 0
    ldi r25, 0
wait_stop:
    lds r16, TWCR
    sbrs r16, 4
    ret
    sbiw r24, 1
    brne wait_stop
    rjmp failure

delay:
    ldi r18, 30
outer:
    ldi r24, 0
    ldi r25, 0
inner:
    sbiw r24, 1
    brne inner
    dec r18
    brne outer
    ret
