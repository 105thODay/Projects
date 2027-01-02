//! Disposable, single-boot loopback load. Event payloads remain in RAM.
//! The controller supplies the complete trace including a final drain interval.
use super::*;

pub(super) struct Plan {
    start_us: i64,
    inputs: Vec<u64>,
    pub(super) erase: u8,
    pub(super) freeze: bool,
    pub(super) delays: [u64; 2],
}

impl Plan {
    pub(super) fn parse(
        args: &Args,
        mode: &Mode,
        iface: Ipv4Addr,
        duration: u64,
    ) -> Result<Option<Self>, String> {
        let start_us = args.number("trial_start_us", 0i64)?;
        if start_us == 0 {
            return Ok(None);
        }
        if !iface.is_loopback()
            || !matches!(mode,Mode::Session(s) if s.objects &&
            matches!(s.storage,Some((_,Startup::Create))) && s.leave_at_ns.is_none() &&
            s.rejoin_at_ns.is_none() && s.close_at_ns.is_none())
        {
            return Err(
                "trial requires a new shared-object loopback session without membership changes"
                    .into(),
            );
        }
        let inputs = args
            .text("trial_inputs_ms", "")
            .split(',')
            .map(|n| n.parse::<u64>().map_err(|_| "bad trial onset"))
            .collect::<Result<Vec<_>, _>>()?;
        let erase = args.number("trial_erase", 0u8)?;
        let freeze = args.number("trial_fixed", 0u8)?;
        let delays = [
            args.number("trial_file_ms", 0u64)?,
            args.number("trial_dir_ms", 0u64)?,
        ];
        if inputs.first().is_none_or(|&n| n < 500)
            || inputs.windows(2).any(|w| w[1] <= w[0])
            || inputs.last().unwrap().saturating_add(500) > duration / 1_000_000
            || duration > 3_600_000_000_000
            || erase > 2
            || freeze > 1
            || delays.iter().any(|d| *d > 100)
        {
            return Err("bad trial trace, erase count, policy or delay".into());
        }
        Ok(Some(Self {
            start_us,
            inputs,
            erase,
            freeze: freeze == 1,
            delays,
        }))
    }

    pub(super) fn wait(&self) -> Result<(), String> {
        let wall = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|e| e.to_string())?
            .as_micros() as i64;
        let lead = self.start_us.saturating_sub(wall);
        if !(0..=10_000_000).contains(&lead) {
            return Err("trial start must be within the next ten seconds".into());
        }
        std::thread::sleep(Duration::from_micros(lead as u64));
        Ok(())
    }

    pub(super) fn local_onsets(&self, utc: i64) -> Result<VecDeque<u64>, String> {
        self.inputs
            .iter()
            .map(|ms| {
                let delta = self.start_us - utc + (*ms as i64) * 1000;
                if delta <= 0 {
                    return Err("missed trial start".into());
                }
                Ok(delta as u64 * 1000)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn plan(extra: &str) -> Result<Config, String> {
        let options=format!("role=leader uid=00000001 session=01020304 succession=00000001,00000002,00000003,00000004,00000005 cells=1 iface=127.0.0.1 voter_dir=x voter_start=create replace_voters=1 shared_objects=1 input_hz=0 trial_start_us=9000000 trial_inputs_ms=500,1100 {extra}");
        Config::from_args(&Args::parse(
            &options
                .split_whitespace()
                .map(String::from)
                .collect::<Vec<_>>(),
        )?)
    }
    #[test]
    fn single_boot_only() {
        for bad in [
            "voter_start=resume",
            "input_hz=1",
            "iface=0.0.0.0",
            "trial_inputs_ms=510,509",
            "trial_erase=3",
            "trial_dir_ms=101",
            "trial_inputs_ms=59900",
            "trial_inputs_ms=0",
        ] {
            assert!(plan(bad).is_err(), "{bad}");
        }
        let t = plan("").unwrap().trial.unwrap();
        assert_eq!(t.local_onsets(9000007).unwrap(), [499993000, 1099993000]);
    }
}
