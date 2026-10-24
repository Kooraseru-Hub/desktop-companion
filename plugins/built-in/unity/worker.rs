//! Trusted built-in Player process. This is a failure boundary, not an OS sandbox.
use anyhow::{Context, Result, ensure};
use companion_plugin_api::motion::{MotionEvaluator, MotionRig, MotionSample, PoseJoint};
use serde::Deserialize;
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    path::Path,
    process::{Child, Command, Stdio},
    sync::{Mutex, mpsc},
    time::Duration,
    time::Instant,
};

const MAX_REPLY: usize = 256 * 1024;

#[derive(Deserialize)]
struct Reply {
    error: Option<String>,
    token: Option<String>,
    joints: Option<Vec<PoseJoint>>,
    walk_duration: f32,
}

struct Process {
    _child: ChildGuard,
    input: TcpStream,
    output: mpsc::Receiver<Result<Vec<u8>>>,
}

struct ChildGuard(Child);
impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Process {
    fn exchange(&mut self, request: &impl serde::Serialize, timeout: Duration) -> Result<Reply> {
        let mut bytes = serde_json::to_vec(request)?;
        ensure!(bytes.len() < 4 * 1024 * 1024, "worker input exceeds budget");
        bytes.push(b'\n');
        self.input
            .write_all(&bytes)
            .context("writing Unity worker request")?;
        self.input.flush()?;
        let result = self
            .output
            .recv_timeout(timeout)
            .context("Unity worker timed out or exited")?;
        let reply: Reply = serde_json::from_slice(&result?)?;
        if let Some(error) = &reply.error {
            ensure!(error.is_empty(), "Unity worker: {error}");
        }
        Ok(reply)
    }
}

/// Owns a trusted worker process and serializes bounded motion evaluation requests.
/// Dropping the process guard terminates and reaps the child.
pub struct Player {
    process: Mutex<Process>,
    bones: std::collections::HashSet<String>,
    duration: f32,
}

impl Player {
    /// Executable selection is supplied by the trusted host, never asset metadata.
    pub fn bind(executable: &Path, rig: MotionRig) -> Result<Self> {
        ensure!(
            !rig.nodes.is_empty() && rig.nodes.len() <= 4096,
            "invalid rig node count"
        );
        ensure!(
            !rig.bones.is_empty() && rig.bones.len() <= 55,
            "invalid rig bone count"
        );
        ensure!(
            rig.twist
                .iter()
                .all(|v| v.is_finite() && (0.0..=1.0).contains(v)),
            "invalid rig twist retention"
        );
        for (index, node) in rig.nodes.iter().enumerate() {
            ensure!(
                node.translation
                    .iter()
                    .chain(&node.rotation)
                    .chain(&node.scale)
                    .all(|v| v.is_finite()),
                "nonfinite rig transform"
            );
            ensure!(node.scale.iter().all(|v| *v > 0.0), "unsupported rig scale");
            ensure!(
                (node.rotation.iter().map(|v| v * v).sum::<f32>() - 1.0).abs() < 0.01,
                "invalid rig rotation"
            );
            let mut current = index as i32;
            for depth in 0..=rig.nodes.len() {
                if current == -1 {
                    break;
                }
                ensure!(
                    current >= 0 && (current as usize) < rig.nodes.len() && depth < rig.nodes.len(),
                    "invalid or cyclic rig parent"
                );
                current = rig.nodes[current as usize].parent;
            }
        }
        let bones: std::collections::HashSet<_> =
            rig.bones.iter().map(|b| b.bone.clone()).collect();
        ensure!(
            bones.len() == rig.bones.len() && rig.bones.iter().all(|b| b.node < rig.nodes.len()),
            "invalid rig bones"
        );
        let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        let mut nonce = [0u8; 32];
        getrandom::fill(&mut nonce)
            .map_err(|e| anyhow::anyhow!("worker authentication entropy: {e}"))?;
        let token = nonce
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        let mut command = Command::new(executable);
        command
            .args([
                "-batchmode",
                "-nographics",
                "-logFile",
                "-",
                "--ipc",
                &listener.local_addr()?.port().to_string(),
                &token,
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        let child = ChildGuard(command.spawn().context("starting built-in Unity Player")?);
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut reader = loop {
            ensure!(
                Instant::now() < deadline,
                "Unity worker connection timed out"
            );
            match listener.accept() {
                Ok((stream, _)) => {
                    stream.set_nonblocking(false)?;
                    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
                    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
                    stream.set_nodelay(true)?;
                    let mut reader = BufReader::new(stream);
                    let mut hello = Vec::new();
                    if reader
                        .by_ref()
                        .take(4097)
                        .read_until(b'\n', &mut hello)
                        .is_ok()
                        && hello.len() <= 4096
                        && let Some(payload) = hello.strip_prefix(b"DCPOSE ")
                        && let Ok(reply) = serde_json::from_slice::<Reply>(payload)
                        && reply.token.as_deref() == Some(&token)
                    {
                        break reader;
                    }
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(10))
                }
                Err(error) => return Err(error.into()),
            }
        };
        reader.get_ref().set_read_timeout(None)?;
        let input = reader.get_ref().try_clone()?;
        let (send, output) = mpsc::sync_channel(4);
        std::thread::spawn(move || {
            loop {
                let mut bytes = Vec::new();
                match reader
                    .by_ref()
                    .take(MAX_REPLY as u64 + 1)
                    .read_until(b'\n', &mut bytes)
                {
                    Ok(0) => break,
                    Ok(_) if bytes.len() > MAX_REPLY => {
                        let _ = send.send(Err(anyhow::anyhow!("worker response exceeds budget")));
                        break;
                    }
                    Ok(_) => {
                        if let Some(payload) = bytes.strip_prefix(b"DCPOSE ")
                            && send.send(Ok(payload.to_vec())).is_err()
                        {
                            break;
                        }
                    }
                    Err(error) => {
                        let _ = send.send(Err(error.into()));
                        break;
                    }
                }
            }
        });
        let mut process = Process {
            _child: child,
            input,
            output,
        };
        let reply = process.exchange(
            &serde_json::json!({"op":"bind", "rig":rig}),
            Duration::from_secs(30),
        )?;
        ensure!(
            reply.walk_duration.is_finite() && reply.walk_duration > 0.0,
            "invalid worker duration"
        );
        let player = Self {
            process: Mutex::new(process),
            bones,
            duration: reply.walk_duration,
        };
        player.validate(reply.joints.context("worker bind pose missing")?)?;
        Ok(player)
    }

    fn validate(&self, joints: Vec<PoseJoint>) -> Result<Vec<PoseJoint>> {
        validate_pose(&self.bones, joints)
    }
}

fn validate_pose(
    bones: &std::collections::HashSet<String>,
    joints: Vec<PoseJoint>,
) -> Result<Vec<PoseJoint>> {
    ensure!(
        joints.len() == bones.len(),
        "worker pose has incorrect joint count"
    );
    let mut seen = std::collections::HashSet::new();
    for joint in &joints {
        ensure!(
            bones.contains(&joint.bone) && seen.insert(&joint.bone),
            "unbound or duplicate worker joint"
        );
        ensure!(
            joint
                .position
                .iter()
                .chain(&joint.rotation)
                .all(|v| v.is_finite())
                && (joint.rotation.iter().map(|v| v * v).sum::<f32>() - 1.0).abs() < 0.01,
            "invalid worker pose transform"
        );
    }
    Ok(joints)
}

impl MotionEvaluator for Player {
    fn sample(&self, request: MotionSample) -> Result<Vec<PoseJoint>> {
        ensure!(
            [
                request.idle_time,
                request.walk_time,
                request.blend,
                request.direction
            ]
            .iter()
            .all(|v| v.is_finite())
                && (0.0..=1.0).contains(&request.blend),
            "invalid live sample"
        );
        let mut value = serde_json::to_value(request)?;
        value["op"] = "sample".into();
        let reply = self
            .process
            .lock()
            .map_err(|_| anyhow::anyhow!("worker lock poisoned"))?
            .exchange(&value, Duration::from_secs(2))?;
        self.validate(reply.joints.context("worker sample missing")?)
    }

    fn walk_duration(&self) -> f32 {
        self.duration
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use companion_plugin_api::motion::{RigBone, RigNode};

    #[test]
    fn invalid_rig_is_rejected_before_launching_a_process() {
        let rig = MotionRig {
            nodes: vec![RigNode {
                parent: 0,
                translation: [0.0; 3],
                rotation: [0.0, 0.0, 0.0, 1.0],
                scale: [1.0; 3],
            }],
            bones: vec![RigBone {
                bone: "hips".into(),
                node: 0,
            }],
            twist: [0.5; 4],
        };
        let error = Player::bind(Path::new("must-not-launch"), rig)
            .err()
            .expect("cyclic rig rejected");
        assert!(error.to_string().contains("cyclic rig"));
    }

    #[test]
    fn worker_results_cannot_change_bound_bones_or_supply_invalid_transforms() {
        let bones = ["hips".into(), "head".into()].into_iter().collect();
        let joint = |name: &str| PoseJoint {
            bone: name.into(),
            position: [0.0; 3],
            rotation: [0.0, 0.0, 0.0, 1.0],
        };
        assert!(validate_pose(&bones, vec![joint("hips"), joint("head")]).is_ok());
        assert!(validate_pose(&bones, vec![joint("hips"), joint("hips")]).is_err());
        assert!(validate_pose(&bones, vec![joint("hips"), joint("unknown")]).is_err());
        assert!(validate_pose(&bones, vec![joint("hips")]).is_err());
        let mut invalid = joint("head");
        invalid.rotation = [0.0; 4];
        assert!(validate_pose(&bones, vec![joint("hips"), invalid]).is_err());
        let mut invalid = joint("head");
        invalid.position[0] = f32::NAN;
        assert!(validate_pose(&bones, vec![joint("hips"), invalid]).is_err());
    }
}
